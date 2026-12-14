use std::collections::{BTreeMap, BTreeSet};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use flate2::write::DeflateEncoder;
use flate2::Compression;
use sha2::{Digest, Sha256};

use crate::error::PackageError;
use crate::manifest::{
    validate_name, validate_relative_path, PackageInfo, PackageManifest, ProjectType,
};

pub const FORMAT_MAJOR: u16 = 1;
pub const FORMAT_MINOR: u16 = 0;
pub const MAGIC: [u8; 8] = *b"MORROWPK";
const INDEX_END: [u8; 8] = *b"MPKEND!!";
const HEADER_LEN: usize = 160;
const HASH_OFFSET: usize = 112;
const MAX_ENTRIES: usize = 4096;
const MAX_ENTRY: u64 = 256 * 1024 * 1024;
const MAX_PACKAGE: u64 = 1024 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum CompressionMethod {
    Stored = 0,
    Deflate = 1,
}

impl CompressionMethod {
    pub fn as_str(self) -> &'static str {
        match self {
            CompressionMethod::Stored => "stored",
            CompressionMethod::Deflate => "deflate",
        }
    }
}

#[derive(Clone, Debug)]
pub struct EntryMeta {
    pub path: String,
    pub offset: u64,
    pub stored_len: u64,
    pub original_len: u64,
    pub method: CompressionMethod,
    pub sha256_hex: String,
}

#[derive(Clone, Debug)]
struct IndexEntry {
    path: String,
    offset: u64,
    stored_len: u64,
    original_len: u64,
    method: CompressionMethod,
    hash: [u8; 32],
}

#[derive(Clone, Copy, Debug)]
struct Header {
    manifest_offset: u64,
    manifest_len: u64,
    index_offset: u64,
    index_len: u64,
    manifest_hash: [u8; 32],
    index_hash: [u8; 32],
    package_hash: [u8; 32],
}

#[derive(Clone, Debug)]
enum Source {
    Path(PathBuf),
    Bytes(Vec<u8>),
}

#[derive(Clone, Debug)]
pub struct PackageReader {
    source: Source,
    manifest: PackageManifest,
    entries: BTreeMap<String, IndexEntry>,
    package_hash: [u8; 32],
}

pub struct PackageBuilder {
    manifest: PackageManifest,
    entries: BTreeMap<String, Vec<u8>>,
    compress: bool,
}

#[derive(Clone, Debug)]
pub struct PackageReport {
    pub path: PathBuf,
    pub package_hash_hex: String,
    pub entries: usize,
    pub raw_bytes: u64,
    pub compressed_entries: usize,
    pub deduplicated_entries: usize,
}

#[derive(Clone, Debug)]
pub struct DependencyView {
    pub name: String,
    pub manifest: PackageManifest,
    pub entries: BTreeMap<String, Vec<u8>>,
}

impl DependencyView {
    pub fn read(&self, path: &str) -> Option<&[u8]> {
        self.entries.get(path).map(Vec::as_slice)
    }
}

impl PackageBuilder {
    pub fn new(manifest: PackageManifest) -> Self {
        PackageBuilder {
            manifest,
            entries: BTreeMap::new(),
            compress: true,
        }
    }

    pub fn manifest(&self) -> &PackageManifest {
        &self.manifest
    }

    /// Disable DEFLATE and store every entry verbatim. Useful for debugging
    /// and for archives whose payload is already compressed.
    pub fn set_compression(&mut self, enabled: bool) {
        self.compress = enabled;
    }

    pub fn add_bytes(&mut self, path: impl Into<String>, bytes: Vec<u8>) {
        self.entries.insert(path.into(), bytes);
    }

    pub fn add_file(
        &mut self,
        path: impl Into<String>,
        disk_path: &Path,
    ) -> Result<(), PackageError> {
        let bytes = std::fs::read(disk_path).map_err(|error| {
            PackageError::Invalid(format!("cannot read `{}`: {error}", disk_path.display()))
        })?;
        self.add_bytes(path, bytes);
        Ok(())
    }

    pub fn add_dependency_archive(
        &mut self,
        name: &str,
        bytes: Vec<u8>,
    ) -> Result<(), PackageError> {
        validate_name(name)?;
        // Validate the nested package before it enters this archive.
        let reader = PackageReader::from_bytes(bytes.clone())?;
        reader.validate()?;
        self.add_bytes(format!("dependencies/{name}.mpk"), bytes);
        Ok(())
    }

    pub fn add_extracted_dependency(
        &mut self,
        name: &str,
        reader: &PackageReader,
    ) -> Result<(), PackageError> {
        validate_name(name)?;
        for path in reader.entry_paths() {
            let bytes = reader.read(&path)?;
            self.add_bytes(format!("dependencies/{name}/{path}"), bytes);
        }
        Ok(())
    }

    pub fn write(&self, path: &Path) -> Result<PackageReport, PackageError> {
        if self.entries.len() + 1 > MAX_ENTRIES {
            return Err(PackageError::Invalid(format!(
                "package has more than {MAX_ENTRIES} entries"
            )));
        }
        let manifest_bytes = self.manifest.to_toml_string()?.into_bytes();
        if manifest_bytes.len() as u64 > MAX_ENTRY {
            return Err(PackageError::Invalid("manifest is too large".into()));
        }
        let mut entries = self.entries.clone();
        entries.insert("manifest".into(), manifest_bytes.clone());
        for (entry_path, bytes) in &entries {
            validate_relative_path(entry_path, "entry")?;
            if bytes.len() as u64 > MAX_ENTRY {
                return Err(PackageError::Invalid(format!(
                    "entry `{entry_path}` is larger than {} bytes",
                    MAX_ENTRY
                )));
            }
            if entry_path == "manifest" && bytes != &manifest_bytes {
                return Err(PackageError::Invalid(
                    "the `manifest` entry must be the package manifest".into(),
                ));
            }
        }

        let manifest_hash = sha256(&manifest_bytes);
        let manifest_offset = HEADER_LEN as u64;
        let data_start = HEADER_LEN + manifest_bytes.len();
        let mut data = Vec::new();
        let mut index = Vec::with_capacity(entries.len());
        index.push(IndexEntry {
            path: "manifest".into(),
            offset: manifest_offset,
            stored_len: manifest_bytes.len() as u64,
            original_len: manifest_bytes.len() as u64,
            method: CompressionMethod::Stored,
            hash: manifest_hash,
        });

        let mut dedup: BTreeMap<(String, u64, u8), (u64, u64)> = BTreeMap::new();
        let mut compressed_entries = 0;
        let mut deduplicated_entries = 0;
        for (entry_path, bytes) in &entries {
            if entry_path == "manifest" {
                continue;
            }
            let (method, stored) = compress(entry_path, bytes, self.compress);
            if method == CompressionMethod::Deflate {
                compressed_entries += 1;
            }
            let hash = sha256(bytes);
            let key = (hex(&hash), bytes.len() as u64, method as u8);
            let (offset, stored_len) = if let Some((offset, stored_len)) = dedup.get(&key) {
                deduplicated_entries += 1;
                (*offset, *stored_len)
            } else {
                let offset = data_start as u64 + data.len() as u64;
                let stored_len = stored.len() as u64;
                data.extend_from_slice(&stored);
                dedup.insert(key, (offset, stored_len));
                (offset, stored_len)
            };
            index.push(IndexEntry {
                path: entry_path.clone(),
                offset,
                stored_len,
                original_len: bytes.len() as u64,
                method,
                hash,
            });
        }

        let index_offset = data_start as u64 + data.len() as u64;
        index.sort_by(|left, right| left.path.cmp(&right.path));
        let index_bytes = encode_index(&index)?;
        let index_hash = sha256(&index_bytes);
        let total_len = index_offset as usize + index_bytes.len();
        if total_len as u64 > MAX_PACKAGE {
            return Err(PackageError::Invalid(format!(
                "package is larger than {MAX_PACKAGE} bytes"
            )));
        }

        let mut output = vec![0u8; total_len];
        output[0..8].copy_from_slice(&MAGIC);
        output[8..10].copy_from_slice(&FORMAT_MAJOR.to_le_bytes());
        output[10..12].copy_from_slice(&FORMAT_MINOR.to_le_bytes());
        output[12..16].copy_from_slice(&0u32.to_le_bytes());
        output[16..24].copy_from_slice(&manifest_offset.to_le_bytes());
        output[24..32].copy_from_slice(&(manifest_bytes.len() as u64).to_le_bytes());
        output[32..40].copy_from_slice(&index_offset.to_le_bytes());
        output[40..48].copy_from_slice(&(index_bytes.len() as u64).to_le_bytes());
        output[48..80].copy_from_slice(&manifest_hash);
        output[80..112].copy_from_slice(&index_hash);
        output[HEADER_LEN..HEADER_LEN + manifest_bytes.len()].copy_from_slice(&manifest_bytes);
        output[data_start..data_start + data.len()].copy_from_slice(&data);
        output[index_offset as usize..].copy_from_slice(&index_bytes);
        let package_hash = sha256(&output);
        output[HASH_OFFSET..HASH_OFFSET + 32].copy_from_slice(&package_hash);

        std::fs::write(path, &output)?;
        Ok(PackageReport {
            path: path.to_path_buf(),
            package_hash_hex: hex(&package_hash),
            entries: index.len(),
            raw_bytes: output.len() as u64,
            compressed_entries,
            deduplicated_entries,
        })
    }
}

fn encode_index(index: &[IndexEntry]) -> Result<Vec<u8>, PackageError> {
    let mut bytes = Vec::new();
    bytes.extend_from_slice(&(index.len() as u32).to_le_bytes());
    for entry in index {
        if entry.path.len() > u32::MAX as usize {
            return Err(PackageError::Invalid("entry path is too long".into()));
        }
        bytes.extend_from_slice(&(entry.path.len() as u32).to_le_bytes());
        bytes.extend_from_slice(entry.path.as_bytes());
        bytes.push(entry.method as u8);
        bytes.push(0);
        bytes.extend_from_slice(&0u16.to_le_bytes());
        bytes.extend_from_slice(&entry.offset.to_le_bytes());
        bytes.extend_from_slice(&entry.stored_len.to_le_bytes());
        bytes.extend_from_slice(&entry.original_len.to_le_bytes());
        bytes.extend_from_slice(&entry.hash);
    }
    bytes.extend_from_slice(&INDEX_END);
    Ok(bytes)
}

impl PackageReader {
    pub fn open(path: &Path) -> Result<Self, PackageError> {
        let bytes = read_header_bytes(path, HEADER_LEN)?;
        let header_bytes = &bytes;
        let header = parse_header(header_bytes)?;
        let length = std::fs::metadata(path)?.len();
        validate_layout(&header, length)?;
        let manifest_bytes = read_range(path, header.manifest_offset, header.manifest_len)?;
        if sha256(&manifest_bytes) != header.manifest_hash {
            return Err(PackageError::Invalid("manifest checksum mismatch".into()));
        }
        let index_bytes = read_range(path, header.index_offset, header.index_len)?;
        if sha256(&index_bytes) != header.index_hash {
            return Err(PackageError::Invalid("index checksum mismatch".into()));
        }
        let manifest = PackageManifest::parse(&String::from_utf8_lossy(&manifest_bytes))?;
        let entries = decode_index(&index_bytes, &header)?;
        Ok(PackageReader {
            source: Source::Path(path.to_path_buf()),
            manifest,
            entries,
            package_hash: header.package_hash,
        })
    }

    pub fn from_bytes(bytes: Vec<u8>) -> Result<Self, PackageError> {
        if bytes.len() < HEADER_LEN {
            return Err(PackageError::Invalid(
                "package is shorter than its header".into(),
            ));
        }
        let header = parse_header(&bytes[..HEADER_LEN])?;
        validate_layout(&header, bytes.len() as u64)?;
        let manifest_bytes = slice_range(&bytes, header.manifest_offset, header.manifest_len)?;
        if sha256(manifest_bytes) != header.manifest_hash {
            return Err(PackageError::Invalid("manifest checksum mismatch".into()));
        }
        let index_bytes = slice_range(&bytes, header.index_offset, header.index_len)?;
        if sha256(index_bytes) != header.index_hash {
            return Err(PackageError::Invalid("index checksum mismatch".into()));
        }
        let manifest = PackageManifest::parse(&String::from_utf8_lossy(manifest_bytes))?;
        let entries = decode_index(index_bytes, &header)?;
        Ok(PackageReader {
            source: Source::Bytes(bytes),
            manifest,
            entries,
            package_hash: header.package_hash,
        })
    }

    pub fn manifest(&self) -> &PackageManifest {
        &self.manifest
    }

    pub fn package_info(&self) -> &PackageInfo {
        &self.manifest.package
    }

    pub fn project_type(&self) -> ProjectType {
        self.manifest.package.kind
    }

    pub fn entry_paths(&self) -> Vec<String> {
        self.entries.keys().cloned().collect()
    }

    pub fn entry_meta(&self, path: &str) -> Option<EntryMeta> {
        self.entries.get(path).map(|entry| EntryMeta {
            path: entry.path.clone(),
            offset: entry.offset,
            stored_len: entry.stored_len,
            original_len: entry.original_len,
            method: entry.method,
            sha256_hex: hex(&entry.hash),
        })
    }

    pub fn read(&self, path: &str) -> Result<Vec<u8>, PackageError> {
        let entry = self
            .entries
            .get(path)
            .ok_or_else(|| PackageError::Invalid(format!("package has no entry `{path}`")))?;
        let stored = self.read_stored(entry)?;
        let bytes = match entry.method {
            CompressionMethod::Stored => stored,
            CompressionMethod::Deflate => {
                let mut decoder = flate2::read::DeflateDecoder::new(stored.as_slice());
                let mut out = Vec::new();
                let limit = entry.original_len.saturating_add(1);
                decoder
                    .by_ref()
                    .take(limit)
                    .read_to_end(&mut out)
                    .map_err(|error| {
                        PackageError::Invalid(format!("cannot inflate `{path}`: {error}"))
                    })?;
                out
            }
        };
        if bytes.len() as u64 != entry.original_len {
            return Err(PackageError::Invalid(format!(
                "entry `{path}` has the wrong uncompressed length"
            )));
        }
        if sha256(&bytes) != entry.hash {
            return Err(PackageError::Invalid(format!(
                "entry `{path}` checksum mismatch"
            )));
        }
        Ok(bytes)
    }

    pub fn package_hash_hex(&self) -> String {
        hex(&self.package_hash)
    }

    /// Decode a `.mbc` entry with the real bytecode loader. Packages do not
    /// trust an opaque bytecode blob: the VM format is validated when a package
    /// exposes its executable or library image.
    pub fn read_bytecode(&self, path: &str) -> Result<morrow_bytecode::Module, PackageError> {
        let bytes = self.read(path)?;
        morrow_bytecode::decode(&bytes)
            .map_err(|error| PackageError::Invalid(format!("invalid bytecode `{path}`: {error}")))
    }

    pub fn validate(&self) -> Result<(), PackageError> {
        let full = self.full_bytes()?;
        let mut copy = full.clone();
        if copy.len() < HASH_OFFSET + 32 {
            return Err(PackageError::Invalid("package is truncated".into()));
        }
        copy[HASH_OFFSET..HASH_OFFSET + 32].fill(0);
        if sha256(&copy) != self.package_hash {
            return Err(PackageError::Invalid("package checksum mismatch".into()));
        }
        for path in self.entry_paths() {
            self.read(&path)?;
        }
        Ok(())
    }

    fn full_bytes(&self) -> Result<Vec<u8>, PackageError> {
        match &self.source {
            Source::Bytes(bytes) => Ok(bytes.clone()),
            Source::Path(path) => Ok(std::fs::read(path)?),
        }
    }

    fn read_stored(&self, entry: &IndexEntry) -> Result<Vec<u8>, PackageError> {
        match &self.source {
            Source::Bytes(bytes) => {
                Ok(slice_range(bytes, entry.offset, entry.stored_len)?.to_vec())
            }
            Source::Path(path) => read_range(path, entry.offset, entry.stored_len),
        }
    }

    pub fn dependency(&self, name: &str) -> Result<Option<DependencyView>, PackageError> {
        validate_name(name)?;
        let nested = format!("dependencies/{name}.mpk");
        let prefix = format!("dependencies/{name}/");
        let nested_exists = self.entries.contains_key(&nested);
        let extracted_exists = self.entries.keys().any(|path| path.starts_with(&prefix));
        if nested_exists && extracted_exists {
            return Err(PackageError::Invalid(format!(
                "dependency `{name}` is stored both nested and extracted"
            )));
        }
        if nested_exists {
            let reader = PackageReader::from_bytes(self.read(&nested)?)?;
            let mut entries = BTreeMap::new();
            for path in reader.entry_paths() {
                entries.insert(path.clone(), reader.read(&path)?);
            }
            return Ok(Some(DependencyView {
                name: name.to_string(),
                manifest: reader.manifest.clone(),
                entries,
            }));
        }
        if extracted_exists {
            let mut entries = BTreeMap::new();
            for path in self.entry_paths() {
                if let Some(relative) = path.strip_prefix(&prefix) {
                    entries.insert(relative.to_string(), self.read(&path)?);
                }
            }
            let manifest_text = entries.get("manifest").ok_or_else(|| {
                PackageError::Invalid(format!("extracted dependency `{name}` has no manifest"))
            })?;
            let manifest = PackageManifest::parse(&String::from_utf8_lossy(manifest_text))?;
            return Ok(Some(DependencyView {
                name: name.to_string(),
                manifest,
                entries,
            }));
        }
        Ok(None)
    }
}

fn compress(path: &str, bytes: &[u8], enabled: bool) -> (CompressionMethod, Vec<u8>) {
    if !enabled || already_compressed(path) || bytes.is_empty() {
        return (CompressionMethod::Stored, bytes.to_vec());
    }
    let mut encoder = DeflateEncoder::new(Vec::new(), Compression::best());
    if encoder.write_all(bytes).is_err() {
        return (CompressionMethod::Stored, bytes.to_vec());
    }
    let Ok(compressed) = encoder.finish() else {
        return (CompressionMethod::Stored, bytes.to_vec());
    };
    if compressed.len() < bytes.len() {
        (CompressionMethod::Deflate, compressed)
    } else {
        (CompressionMethod::Stored, bytes.to_vec())
    }
}

fn already_compressed(path: &str) -> bool {
    let extension = Path::new(path)
        .extension()
        .and_then(|ext| ext.to_str())
        .map(str::to_ascii_lowercase);
    matches!(
        extension.as_deref(),
        Some(
            "png"
                | "jpg"
                | "jpeg"
                | "gif"
                | "webp"
                | "zip"
                | "gz"
                | "bz2"
                | "xz"
                | "zst"
                | "mpk"
                | "mbc"
                | "pdf"
                | "mp3"
                | "mp4"
                | "ogg"
                | "woff"
                | "woff2"
                | "br"
                | "7z"
                | "jar"
        )
    )
}

fn parse_header(bytes: &[u8]) -> Result<Header, PackageError> {
    if bytes.len() < HEADER_LEN {
        return Err(PackageError::Invalid("package header is truncated".into()));
    }
    if bytes[0..8] != MAGIC {
        return Err(PackageError::Invalid(
            "not a Morrow package: wrong magic bytes".into(),
        ));
    }
    let major = u16::from_le_bytes([bytes[8], bytes[9]]);
    let minor = u16::from_le_bytes([bytes[10], bytes[11]]);
    if major != FORMAT_MAJOR || minor > FORMAT_MINOR {
        return Err(PackageError::UnsupportedVersion {
            found_major: major,
            found_minor: minor,
        });
    }
    let flags = u32::from_le_bytes(bytes[12..16].try_into().expect("four bytes"));
    if flags != 0 {
        return Err(PackageError::Invalid(format!(
            "package uses unknown format flags 0x{flags:08x}"
        )));
    }
    Ok(Header {
        manifest_offset: read_u64(bytes, 16),
        manifest_len: read_u64(bytes, 24),
        index_offset: read_u64(bytes, 32),
        index_len: read_u64(bytes, 40),
        manifest_hash: bytes[48..80].try_into().expect("32 bytes"),
        index_hash: bytes[80..112].try_into().expect("32 bytes"),
        package_hash: bytes[112..144].try_into().expect("32 bytes"),
    })
}

fn validate_layout(header: &Header, length: u64) -> Result<(), PackageError> {
    if length > MAX_PACKAGE {
        return Err(PackageError::Invalid(format!(
            "package is larger than {MAX_PACKAGE} bytes"
        )));
    }
    if header.manifest_offset != HEADER_LEN as u64 {
        return Err(PackageError::Invalid(
            "manifest must start directly after the header".into(),
        ));
    }
    if header.manifest_len > MAX_ENTRY {
        return Err(PackageError::Invalid("manifest is too large".into()));
    }
    let manifest_end = header
        .manifest_offset
        .checked_add(header.manifest_len)
        .ok_or_else(|| PackageError::Invalid("manifest length overflows".into()))?;
    if manifest_end > length {
        return Err(PackageError::Invalid("manifest is truncated".into()));
    }
    let index_end = header
        .index_offset
        .checked_add(header.index_len)
        .ok_or_else(|| PackageError::Invalid("index length overflows".into()))?;
    if index_end != length {
        return Err(PackageError::Invalid(
            "index must end at the end of the package".into(),
        ));
    }
    if header.index_offset < manifest_end {
        return Err(PackageError::Invalid("index overlaps the manifest".into()));
    }
    Ok(())
}

fn decode_index(
    bytes: &[u8],
    header: &Header,
) -> Result<BTreeMap<String, IndexEntry>, PackageError> {
    let mut cursor = Cursor::new(bytes);
    let count = cursor.u32()? as usize;
    if count == 0 || count > MAX_ENTRIES {
        return Err(PackageError::Invalid(format!(
            "invalid package entry count {count}"
        )));
    }
    let mut entries = BTreeMap::new();
    for _ in 0..count {
        let path_len = cursor.u32()? as usize;
        if path_len == 0 || path_len > 4096 {
            return Err(PackageError::Invalid("invalid entry path length".into()));
        }
        let path = String::from_utf8(cursor.take(path_len)?.to_vec())
            .map_err(|_| PackageError::Invalid("entry path is not UTF-8".into()))?;
        validate_relative_path(&path, "entry")?;
        let method_byte = cursor.u8()?;
        let method = match method_byte {
            0 => CompressionMethod::Stored,
            1 => CompressionMethod::Deflate,
            other => {
                return Err(PackageError::Invalid(format!(
                    "entry `{path}` uses unknown compression method {other}"
                )))
            }
        };
        let flags = cursor.u8()?;
        if flags != 0 {
            return Err(PackageError::Invalid(format!(
                "entry `{path}` uses unknown flags"
            )));
        }
        let reserved = cursor.u16()?;
        if reserved != 0 {
            return Err(PackageError::Invalid(format!(
                "entry `{path}` has a nonzero reserved field"
            )));
        }
        let offset = cursor.u64()?;
        let stored_len = cursor.u64()?;
        let original_len = cursor.u64()?;
        let mut hash = [0u8; 32];
        hash.copy_from_slice(cursor.take(32)?);
        if original_len > MAX_ENTRY {
            return Err(PackageError::Invalid(format!(
                "entry `{path}` is larger than {MAX_ENTRY} bytes"
            )));
        }
        if stored_len > MAX_ENTRY {
            return Err(PackageError::Invalid(format!(
                "stored entry `{path}` is larger than {MAX_ENTRY} bytes"
            )));
        }
        let end = offset
            .checked_add(stored_len)
            .ok_or_else(|| PackageError::Invalid("entry offset overflows".into()))?;
        if offset < HEADER_LEN as u64 || end > header.index_offset {
            return Err(PackageError::Invalid(format!(
                "entry `{path}` points outside the data area"
            )));
        }
        if entries.contains_key(&path) {
            return Err(PackageError::Invalid(format!(
                "duplicate package entry `{path}`"
            )));
        }
        entries.insert(
            path.clone(),
            IndexEntry {
                path,
                offset,
                stored_len,
                original_len,
                method,
                hash,
            },
        );
    }
    if cursor.take(8)? != INDEX_END {
        return Err(PackageError::Invalid(
            "package index has no end marker".into(),
        ));
    }
    if cursor.remaining() != 0 {
        return Err(PackageError::Invalid(
            "package index has trailing bytes".into(),
        ));
    }
    let manifest = entries
        .get("manifest")
        .ok_or_else(|| PackageError::Invalid("package has no `manifest` entry".into()))?;
    if manifest.offset != header.manifest_offset || manifest.stored_len != header.manifest_len {
        return Err(PackageError::Invalid(
            "`manifest` entry does not match the header".into(),
        ));
    }
    Ok(entries)
}

struct Cursor<'a> {
    bytes: &'a [u8],
    position: usize,
}

impl<'a> Cursor<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Cursor { bytes, position: 0 }
    }

    fn take(&mut self, count: usize) -> Result<&'a [u8], PackageError> {
        let end = self
            .position
            .checked_add(count)
            .ok_or_else(|| PackageError::Invalid("index length overflows".into()))?;
        if end > self.bytes.len() {
            return Err(PackageError::Invalid("package index is truncated".into()));
        }
        let slice = &self.bytes[self.position..end];
        self.position = end;
        Ok(slice)
    }

    fn u8(&mut self) -> Result<u8, PackageError> {
        Ok(self.take(1)?[0])
    }

    fn u16(&mut self) -> Result<u16, PackageError> {
        Ok(u16::from_le_bytes(
            self.take(2)?.try_into().expect("two bytes"),
        ))
    }

    fn u32(&mut self) -> Result<u32, PackageError> {
        Ok(u32::from_le_bytes(
            self.take(4)?.try_into().expect("four bytes"),
        ))
    }

    fn u64(&mut self) -> Result<u64, PackageError> {
        Ok(u64::from_le_bytes(
            self.take(8)?.try_into().expect("eight bytes"),
        ))
    }

    fn remaining(&self) -> usize {
        self.bytes.len() - self.position
    }
}

fn read_u64(bytes: &[u8], offset: usize) -> u64 {
    u64::from_le_bytes(bytes[offset..offset + 8].try_into().expect("eight bytes"))
}

fn read_header_bytes(path: &Path, count: usize) -> Result<Vec<u8>, PackageError> {
    let mut file = std::fs::File::open(path)?;
    let mut bytes = vec![0u8; count];
    file.read_exact(&mut bytes)?;
    Ok(bytes)
}

fn read_range(path: &Path, offset: u64, length: u64) -> Result<Vec<u8>, PackageError> {
    let mut file = std::fs::File::open(path)?;
    use std::io::{Seek, SeekFrom};
    file.seek(SeekFrom::Start(offset))?;
    let mut bytes = Vec::with_capacity(length as usize);
    file.take(length).read_to_end(&mut bytes)?;
    if bytes.len() as u64 != length {
        return Err(PackageError::Invalid(
            "package is truncated while reading an entry".into(),
        ));
    }
    Ok(bytes)
}

fn slice_range(bytes: &[u8], offset: u64, length: u64) -> Result<&[u8], PackageError> {
    let start = usize::try_from(offset)
        .map_err(|_| PackageError::Invalid("entry offset does not fit in memory".into()))?;
    let end = start
        .checked_add(
            usize::try_from(length)
                .map_err(|_| PackageError::Invalid("entry length does not fit in memory".into()))?,
        )
        .ok_or_else(|| PackageError::Invalid("entry range overflows".into()))?;
    bytes
        .get(start..end)
        .ok_or_else(|| PackageError::Invalid("entry points outside the package".into()))
}

pub fn sha256(bytes: &[u8]) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    hasher.finalize().into()
}

pub fn hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        use std::fmt::Write;
        write!(out, "{byte:02x}").expect("writing to String cannot fail");
    }
    out
}

pub fn format_version() -> (u16, u16) {
    (FORMAT_MAJOR, FORMAT_MINOR)
}

pub fn is_compressed_extension(path: &str) -> bool {
    already_compressed(path)
}

pub fn entry_count_without_manifest(reader: &PackageReader) -> usize {
    reader
        .entry_paths()
        .iter()
        .filter(|path| path.as_str() != "manifest")
        .count()
}

pub fn sorted_entry_paths(reader: &PackageReader) -> Vec<String> {
    let mut paths: Vec<String> = reader.entry_paths();
    paths.sort();
    paths.dedup();
    paths
}

pub fn data_offsets(reader: &PackageReader) -> BTreeMap<String, u64> {
    reader
        .entries
        .iter()
        .map(|(path, entry)| (path.clone(), entry.offset))
        .collect()
}

pub fn unique_paths(reader: &PackageReader) -> BTreeSet<String> {
    reader.entry_paths().into_iter().collect()
}
