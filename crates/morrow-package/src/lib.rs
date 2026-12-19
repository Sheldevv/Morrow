//! The Morrow package format (`.mpk`), manifests, headers and documentation.
//!
//! `.mpk` is a custom versioned container, not a renamed ZIP. The header names
//! a manifest and an index; entry payloads are addressed by offset, so opening
//! a package reads only the header, manifest and index. Entries may be stored or
//! DEFLATE-compressed, are checked with SHA-256, and are sorted for reproducible
//! output. Nested `.mpk` dependencies and extracted dependency directories are
//! two representations of the same logical package; `PackageReader::dependency`
//! exposes both through one view.

mod container;
mod error;
mod headers;
pub mod identity;
mod manifest;
pub mod semver;
mod signature;
pub mod surface;

pub use container::{
    data_offsets, entry_count_without_manifest, format_version, hex, is_compressed_extension,
    sha256, sorted_entry_paths, unique_paths, CompressionMethod, DependencyView, EntryMeta,
    PackageBuilder, PackageReader, PackageReport, FORMAT_MAJOR, FORMAT_MINOR,
};
pub use error::PackageError;
pub use headers::{
    format_type, generate_header, validate_docs, ApiHeader, DocBlock, DocParam, DocWarning,
    HeaderItem, HEADER_FORMAT,
};
pub use identity::{
    cache_stem, resolve_request, validate_package_id, PackageId, PackageIdError, ResolveError,
    OFFICIAL_NAMESPACES,
};
pub use manifest::{
    validate_name, validate_relative_path, DependencyRepresentation, DependencySpec, PackageInfo,
    PackageManifest, PluginManifest, ProjectType, MANIFEST_FILE, PLUGIN_API_VERSION,
    PLUGIN_MANIFEST_FILE,
};
pub use signature::{
    decode_key_file, encode_key_file, generate_seed, public_key_hex, sign_package_hash,
    verify_package_signature, PackageSignature, KEY_FILE_HEADER, SIGNATURE_FORMAT,
};
pub use surface::{
    c_abi_descriptor, c_abi_functions, c_headers_source, combine_native_source, import_name,
    mh_source, surface_from_directory, surface_from_package, CAbiDescriptor, CAbiField,
    CAbiFunction, CAbiStruct, CAbiType, PackageSurface,
};

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn manifest(kind: ProjectType, name: &str) -> PackageManifest {
        PackageManifest {
            package: PackageInfo {
                name: name.into(),
                version: "0.1.0".into(),
                kind,
                edition: Some("2026".into()),
                description: Some("test package".into()),
                license: Some("MIT".into()),
                authors: Vec::new(),
                keywords: Vec::new(),
                categories: Vec::new(),
                homepage: None,
                repository: None,
                documentation: None,
                private: false,
            },
            dependencies: Default::default(),
            dev_dependencies: Default::default(),
            plugin_grants: Vec::new(),
            raw: toml::Value::Table(Default::default()),
        }
    }

    fn build(bytes: &[(&str, &[u8])], name: &str) -> (PathBuf, PackageReport) {
        let directory = std::env::temp_dir().join(format!(
            "morrow-package-test-{}-{}",
            std::process::id(),
            name
        ));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).unwrap();
        let mut builder = PackageBuilder::new(manifest(ProjectType::Application, name));
        for (path, bytes) in bytes {
            builder.add_bytes(*path, bytes.to_vec());
        }
        let path = directory.join(format!("{name}.mpk"));
        let report = builder.write(&path).unwrap();
        (path, report)
    }

    #[test]
    fn package_round_trips_and_is_deterministic() {
        let directory = std::env::temp_dir().join(format!(
            "morrow-package-deterministic-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).unwrap();
        let mut builder = PackageBuilder::new(manifest(ProjectType::Application, "demo"));
        builder.add_bytes("bytecode/main.mbc", b"bytecode".to_vec());
        builder.add_bytes("resources/message.txt", vec![b'x'; 4096]);
        builder.add_bytes("docs/guide.md", b"# Guide\n".to_vec());
        builder.add_bytes("resources/logo.png", vec![0u8; 128]);
        let first = directory.join("first.mpk");
        let second = directory.join("second.mpk");
        let first_report = builder.write(&first).unwrap();
        builder.write(&second).unwrap();
        assert_eq!(
            std::fs::read(&first).unwrap(),
            std::fs::read(&second).unwrap()
        );
        assert!(first_report.raw_bytes > 0);
        assert!(first_report.compressed_entries >= 1);

        let reader = PackageReader::open(&first).unwrap();
        assert_eq!(reader.manifest().package.name, "demo");
        assert_eq!(reader.read("bytecode/main.mbc").unwrap(), b"bytecode");
        assert_eq!(reader.read("resources/message.txt").unwrap().len(), 4096);
        assert_eq!(reader.read("resources/logo.png").unwrap().len(), 128);
        assert!(
            reader
                .entry_meta("resources/message.txt")
                .unwrap()
                .original_len
                == 4096
        );
        assert!(reader.package_hash_hex().len() == 64);
        reader.validate().unwrap();
        let _ = std::fs::remove_dir_all(directory);
    }

    #[test]
    fn manifest_round_trips_dependencies() {
        let text = r#"
[package]
name = "app"
version = "1.2.3"
kind = "application"

[dependencies]
graphics = "1.0"
audio = { path = "../audio", representation = "extracted" }

[dev-dependencies]
wasm = { path = "../wasm" }

[plugins]
grant = ["project-read"]
"#;
        let parsed = PackageManifest::parse(text).unwrap();
        assert_eq!(parsed.dependencies.len(), 2);
        assert_eq!(
            parsed.dependencies["audio"].representation,
            DependencyRepresentation::Extracted
        );
        assert_eq!(parsed.plugin_grants, ["project-read"]);
        let serialized = parsed.to_toml_string().unwrap();
        let reparsed = PackageManifest::parse(&serialized).unwrap();
        assert_eq!(reparsed.dependencies, parsed.dependencies);
        assert_eq!(reparsed.package.kind, ProjectType::Application);
    }

    #[test]
    fn corrupt_magic_hash_and_truncation_are_rejected() {
        let (path, _) = build(&[("data.txt", b"hello")], "corrupt");
        let mut bytes = std::fs::read(&path).unwrap();
        bytes[0] = b'X';
        assert!(PackageReader::from_bytes(bytes).is_err());

        let (path, _) = build(&[("data.txt", b"hello")], "corrupt-hash");
        let mut bytes = std::fs::read(&path).unwrap();
        let manifest_len =
            u64::from_le_bytes(bytes[24..32].try_into().expect("manifest length")) as usize;
        let payload = 160 + manifest_len;
        bytes[payload] ^= 0xff;
        let reader = PackageReader::from_bytes(bytes.clone()).unwrap();
        assert!(reader.validate().is_err());
        // Opening does not read entry payloads, so this proves lazy loading.
        assert!(PackageReader::from_bytes(bytes.clone()).is_ok());

        let (path, _) = build(&[("data.txt", b"hello")], "corrupt-truncated");
        let bytes = std::fs::read(&path).unwrap();
        assert!(PackageReader::from_bytes(bytes[..bytes.len() - 4].to_vec()).is_err());
    }

    #[test]
    fn traversal_and_duplicate_paths_are_rejected() {
        let mut builder = PackageBuilder::new(manifest(ProjectType::Application, "bad"));
        builder.add_bytes("../escape.txt", b"bad".to_vec());
        let path = std::env::temp_dir().join(format!("bad-{}.mpk", std::process::id()));
        assert!(builder.write(&path).is_err());
        let _ = std::fs::remove_file(path);

        let (path, _) = build(&[("data.txt", b"hello")], "dup");
        let reader = PackageReader::open(&path).unwrap();
        let mut builder = PackageBuilder::new(manifest(ProjectType::Application, "dup"));
        builder.add_extracted_dependency("dep", &reader).unwrap();
        let output = std::env::temp_dir().join(format!("dup-out-{}.mpk", std::process::id()));
        builder.write(&output).unwrap();
        let reader = PackageReader::open(&output).unwrap();
        assert!(reader.read("dependencies/dep/data.txt").is_ok());
        let _ = std::fs::remove_file(output);
    }

    #[test]
    fn compressed_entries_reuse_offsets_for_identical_content() {
        let (path, report) = build(
            &[
                ("a.txt", &vec![b'a'; 8192]),
                ("b.txt", &vec![b'a'; 8192]),
                ("photo.jpg", &vec![0u8; 8192]),
            ],
            "dedup",
        );
        assert!(report.compressed_entries >= 1);
        assert!(report.deduplicated_entries >= 1);
        let reader = PackageReader::open(&path).unwrap();
        assert_eq!(
            reader.entry_meta("a.txt").unwrap().offset,
            reader.entry_meta("b.txt").unwrap().offset
        );
        assert_eq!(
            reader.entry_meta("photo.jpg").unwrap().method,
            CompressionMethod::Stored
        );
    }

    #[test]
    fn nested_and_extracted_dependencies_have_one_shape() {
        let (dependency_path, _) = build(
            &[
                ("bytecode/lib.mbc", b"library"),
                ("resources/data.txt", b"resource"),
                ("headers/lib.mh", b"header"),
            ],
            "dep",
        );
        let dependency = PackageReader::open(&dependency_path).unwrap();
        let nested = PackageBuilder::new(manifest(ProjectType::Application, "nested"));
        let extracted = PackageBuilder::new(manifest(ProjectType::Application, "extracted"));
        let mut nested = nested;
        let mut extracted = extracted;
        nested
            .add_dependency_archive("graphics", std::fs::read(&dependency_path).unwrap())
            .unwrap();
        extracted
            .add_extracted_dependency("graphics", &dependency)
            .unwrap();
        let directory = std::env::temp_dir().join(format!(
            "morrow-package-dependencies-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).unwrap();
        let nested_path = directory.join("nested.mpk");
        let extracted_path = directory.join("extracted.mpk");
        nested.write(&nested_path).unwrap();
        extracted.write(&extracted_path).unwrap();
        let nested_reader = PackageReader::open(&nested_path).unwrap();
        let extracted_reader = PackageReader::open(&extracted_path).unwrap();
        let a = nested_reader.dependency("graphics").unwrap().unwrap();
        let b = extracted_reader.dependency("graphics").unwrap().unwrap();
        assert_eq!(a.manifest.package, b.manifest.package);
        assert_eq!(a.entries, b.entries);
        assert!(a.read("manifest").is_some());
        assert!(a.read("data.txt").is_none());
        let _ = std::fs::remove_dir_all(directory);
    }

    #[test]
    fn header_json_and_doc_validation() {
        let source = r#"
/**
 * Adds two numbers.
 * @param {Int} a - First.
 * @param {Text} b - Second.
 * @returns {Int} Sum.
 */
pub fn add(a: Int, b: Int) -> Int = a + b

/// Public data.
pub type Point = { x: Int, y: Int }

pub extend Point {
    /**
     * Returns the x coordinate.
     * @returns {Int} The x value.
     */
    fn xValue(self: view Point) -> Int = self.x
}
"#;
        let parsed = morrow_syntax::parse_program(source);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let manifest = manifest(ProjectType::Library, "math");
        let header = generate_header(&manifest, &parsed.program, source).unwrap();
        assert_eq!(header.items.len(), 3);
        let function = header.items.iter().find(|item| item.name == "add").unwrap();
        assert_eq!(function.docs.summary, "Adds two numbers.");
        assert_eq!(function.docs.params["a"].ty.as_deref(), Some("Int"));
        let warnings = validate_docs(&header);
        assert!(warnings
            .iter()
            .any(|warning| warning.message.contains("`b`")));
        let json = header.to_json_pretty().unwrap();
        let round_trip = ApiHeader::from_json(&json).unwrap();
        assert_eq!(round_trip, header);
        assert!(header.to_markdown().contains("Adds two numbers."));
        let point = header
            .items
            .iter()
            .find(|item| item.name == "Point")
            .unwrap();
        assert_eq!(point.docs.summary, "Public data.");
        let method = header
            .items
            .iter()
            .find(|item| item.name == "Point.xValue")
            .expect("public extension method");
        assert_eq!(method.kind, "method");
        assert_eq!(method.docs.summary, "Returns the x coordinate.");
        assert!(method
            .signature
            .starts_with("fn Point.xValue(self: view Point)"));
    }

    #[test]
    fn attribute_docs_are_merged() {
        let source = r#"
@doc("Calculates the area.")
@param(width, "Rectangle width.")
@param(height, "Rectangle height.")
@returns("Rectangle area.")
pub fn rectangleArea(width: Float, height: Float) -> Float = width * height
"#;
        let parsed = morrow_syntax::parse_program(source);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let manifest = manifest(ProjectType::Library, "math");
        let header = generate_header(&manifest, &parsed.program, source).unwrap();
        let item = &header.items[0];
        assert_eq!(item.docs.summary, "Calculates the area.");
        assert_eq!(item.docs.params["width"].text, "Rectangle width.");
        assert_eq!(item.docs.returns.as_deref(), Some("Rectangle area."));
    }

    #[test]
    fn plugin_manifest_rejects_unsafe_paths() {
        let text = r#"
[plugin]
name = "wasm"
version = "0.1.0"
api = 1
entry = "../escape"
"#;
        assert!(PluginManifest::parse(text).is_err());
        let good = r#"
[plugin]
name = "wasm"
version = "0.1.0"
api = 1
entry = "bin/morrow-wasm"
permissions = ["project-read"]
"#;
        let plugin = PluginManifest::parse(good).unwrap();
        assert_eq!(plugin.api, 1);
        assert_eq!(plugin.permissions, ["project-read"]);
    }
}
