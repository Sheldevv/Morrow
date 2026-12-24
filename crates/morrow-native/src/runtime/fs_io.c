/* Morrow native runtime: paths, files, streams, console I/O, assets, args,
   environment and host-system helpers.

   This file is appended to runtime/core.c in the same translation unit. All
   helpers are `static` and prefixed `m_rt_`. It mirrors the interpreter
   implementations in host_fs.rs, host_sys.rs, stdlib_ext.rs and stdlib_sys.rs. */

#ifndef EIO
#define EIO 5
#endif

#ifndef _WIN32
#include <dirent.h>
#include <errno.h>
#include <limits.h>
#include <sys/stat.h>
#include <sys/types.h>
#include <unistd.h>

/* These POSIX declarations are hidden by strict -std=c11 without feature
   macros, which cannot be defined here because core.c already included the
   system headers. Declare the exact prototypes we need. */
extern int lstat(const char *path, struct stat *buf);
extern ssize_t readlink(const char *path, char *buf, size_t bufsiz);
extern int symlink(const char *target, const char *linkpath);
extern int setenv(const char *name, const char *value, int overwrite);
extern int unsetenv(const char *name);
extern int nanosleep(const struct timespec *req, struct timespec *rem);
extern char **environ;
#ifdef __linux__
extern int clock_gettime(int clock_id, struct timespec *tp);
#define MR_RT_CLOCK_MONOTONIC_ID 1
#endif
#else
#include <direct.h>
#include <io.h>
#include <sys/stat.h>
#include <windows.h>
#define PATH_MAX 4096
#endif

typedef enum MRtIoKind {
    MR_RT_IO_OK = 0,
    MR_RT_IO_NOT_FOUND = 1,
    MR_RT_IO_DENIED = 2,
    MR_RT_IO_OTHER = 3
} MRtIoKind;

typedef struct MRtIoError {
    MRtIoKind kind;
    MStr *message;
} MRtIoError;

static void m_rt_io_clear(MRtIoError *error) {
    if (error) {
        error->kind = MR_RT_IO_OK;
        error->message = NULL;
    }
}

static void m_rt_io_set_other(MRtIoError *error, const char *message) {
    if (error) {
        error->kind = MR_RT_IO_OTHER;
        error->message = m_text(message ? message : "I/O error");
    }
}

static void m_rt_io_set_kind(MRtIoError *error, MRtIoKind kind, const char *message) {
    if (!error) return;
    error->kind = kind;
    if (kind == MR_RT_IO_OTHER) {
        error->message = m_text(message ? message : "I/O error");
    } else {
        error->message = NULL;
    }
}

static void m_rt_io_set_errno(MRtIoError *error, int code) {
    if (!error) return;
    MRtIoKind kind = MR_RT_IO_OTHER;
#ifdef ENOENT
    if (code == ENOENT || code == ENOTDIR) kind = MR_RT_IO_NOT_FOUND;
#endif
#ifdef EACCES
    if (code == EACCES) kind = MR_RT_IO_DENIED;
#endif
#ifdef EPERM
    if (code == EPERM) kind = MR_RT_IO_DENIED;
#endif
    error->kind = kind;
    error->message = kind == MR_RT_IO_OTHER ? m_text(code ? strerror(code) : "I/O error") : NULL;
}

static MStr *m_rt_mstr_copy(MStr *text) {
    if (!text) return m_text("");
    return m_text_n(text->data, text->len);
}

static MStr *m_rt_mstr_from_parts(const char *a, size_t a_len, const char *b, size_t b_len) {
    MBuf out = {0};
    m_buf_push(&out, a, a_len);
    m_buf_push(&out, b, b_len);
    MStr *result = m_text_n(out.data ? out.data : "", out.len);
    free(out.data);
    return result;
}

/* Strict UTF-8 validation (rejects overlongs, surrogates and values above
   U+10FFFF), matching Rust's String::from_utf8. */
static bool m_rt_utf8_valid(const char *data, size_t len) {
    size_t i = 0;
    while (i < len) {
        unsigned char c = (unsigned char)data[i];
        if (c < 0x80) {
            i += 1;
            continue;
        }
        size_t need;
        uint32_t cp;
        if ((c & 0xE0) == 0xC0) {
            need = 2;
            cp = c & 0x1F;
        } else if ((c & 0xF0) == 0xE0) {
            need = 3;
            cp = c & 0x0F;
        } else if ((c & 0xF8) == 0xF0) {
            need = 4;
            cp = c & 0x07;
        } else {
            return false;
        }
        if (i + need > len) return false;
        for (size_t k = 1; k < need; k++) {
            unsigned char next = (unsigned char)data[i + k];
            if ((next & 0xC0) != 0x80) return false;
            cp = (cp << 6) | (uint32_t)(next & 0x3F);
        }
        if (need == 2 && cp < 0x80) return false;
        if (need == 3 && cp < 0x800) return false;
        if (need == 4 && cp < 0x10000) return false;
        if (cp > 0x10FFFF) return false;
        if (cp >= 0xD800 && cp <= 0xDFFF) return false;
        i += need;
    }
    return true;
}

static MStr *m_rt_strip_line_ending(MStr *line) {
    size_t end = line->len;
    if (end > 0 && line->data[end - 1] == '\n') end--;
    if (end > 0 && line->data[end - 1] == '\r') end--;
    return m_text_n(line->data, end);
}

/* ------------------------------------------------------------------------- */
/* Paths (`std.fs.*`)                                                        */
/* ------------------------------------------------------------------------- */

static char m_rt_path_separator_char(void) {
#ifdef _WIN32
    return '\\';
#else
    return '/';
#endif
}

static bool m_rt_path_is_sep(char c) {
#ifdef _WIN32
    return c == '/' || c == '\\';
#else
    return c == '/';
#endif
}

static bool m_rt_path_has_prefix(const char *data, size_t len) {
#ifdef _WIN32
    return len >= 2 && data[1] == ':' && ((data[0] >= 'A' && data[0] <= 'Z') || (data[0] >= 'a' && data[0] <= 'z'));
#else
    (void)data;
    (void)len;
    return false;
#endif
}

static size_t m_rt_path_prefix_len(const char *data, size_t len) {
    if (m_rt_path_has_prefix(data, len)) return 2;
    return 0;
}

static bool m_rt_path_str_is_absolute(const char *data, size_t len) {
    if (len == 0) return false;
    if (m_rt_path_is_sep(data[0])) return true;
#ifdef _WIN32
    if (m_rt_path_has_prefix(data, len) && len >= 3 && m_rt_path_is_sep(data[2])) return true;
#endif
    return false;
}

static MStr *m_rt_path_join(MStr *left, MStr *right) {
    if (!right || right->len == 0) return m_rt_mstr_copy(left);
    if (m_rt_path_str_is_absolute(right->data, right->len)) return m_rt_mstr_copy(right);
    if (!left || left->len == 0) return m_rt_mstr_copy(right);
    size_t left_len = left->len;
    while (left_len > 0 && m_rt_path_is_sep(left->data[left_len - 1])) left_len--;
    if (left_len == 0 && m_rt_path_is_sep(left->data[0])) left_len = 1;
    char sep = m_rt_path_separator_char();
    size_t right_start = 0;
    while (right_start < right->len && m_rt_path_is_sep(right->data[right_start])) right_start++;
    MBuf out = {0};
    m_buf_push(&out, left->data, left_len);
    if (left_len == 0 || !m_rt_path_is_sep(left->data[left_len - 1])) {
        m_buf_push(&out, &sep, 1);
    }
    m_buf_push(&out, right->data + right_start, right->len - right_start);
    MStr *result = m_text_n(out.data ? out.data : "", out.len);
    free(out.data);
    return result;
}

typedef struct MRtPathComponent {
    size_t start;
    size_t end;
    bool root;
    bool parent;
} MRtPathComponent;

static MRtPathComponent *m_rt_path_components_raw(const char *data, size_t len, size_t *count_out, size_t *prefix_out) {
    MRtPathComponent *items = NULL;
    size_t count = 0;
    size_t cap = 0;
    size_t prefix = m_rt_path_prefix_len(data, len);
    size_t i = prefix;
    if (i < len && m_rt_path_is_sep(data[i])) {
        if (cap == 0) { cap = 8; items = (MRtPathComponent *)malloc(cap * sizeof(*items)); }
        items[count++] = (MRtPathComponent){0, 1, true, false};
        while (i < len && m_rt_path_is_sep(data[i])) i++;
    }
    while (i < len) {
        while (i < len && m_rt_path_is_sep(data[i])) i++;
        size_t start = i;
        while (i < len && !m_rt_path_is_sep(data[i])) i++;
        size_t end = i;
        if (end == start) continue;
        if (end - start == 1 && data[start] == '.') continue;
        if (cap == 0) { cap = 8; items = (MRtPathComponent *)malloc(cap * sizeof(*items)); }
        if (count == cap) {
            cap *= 2;
            items = (MRtPathComponent *)realloc(items, cap * sizeof(*items));
            if (!items) { fputs("morrow: out of memory\n", stderr); exit(1); }
        }
        bool parent = end - start == 2 && data[start] == '.' && data[start + 1] == '.';
        items[count++] = (MRtPathComponent){start, end, false, parent};
    }
    if (count_out) *count_out = count;
    if (prefix_out) *prefix_out = prefix;
    return items;
}

static MStr *m_rt_path_normalize(MStr *path) {
    const char *data = path->data;
    size_t len = path->len;
    size_t prefix = m_rt_path_prefix_len(data, len);
    size_t i = prefix;
    bool rooted = false;
    if (i < len && m_rt_path_is_sep(data[i])) {
        rooted = true;
        while (i < len && m_rt_path_is_sep(data[i])) i++;
    }
    typedef struct Part { size_t start; size_t end; } Part;
    Part *parts = NULL;
    size_t count = 0, cap = 0;
    while (i < len) {
        while (i < len && m_rt_path_is_sep(data[i])) i++;
        size_t start = i;
        while (i < len && !m_rt_path_is_sep(data[i])) i++;
        size_t end = i;
        if (end == start) continue;
        if (end - start == 1 && data[start] == '.') continue;
        bool parent = end - start == 2 && data[start] == '.' && data[start + 1] == '.';
        if (parent) {
            if (count > 0 && !(parts[count - 1].end - parts[count - 1].start == 2 &&
                               data[parts[count - 1].start] == '.' && data[parts[count - 1].start + 1] == '.')) {
                count--;
            } else if (!rooted) {
                if (count == cap) {
                    cap = cap ? cap * 2 : 8;
                    parts = (Part *)realloc(parts, cap * sizeof(*parts));
                    if (!parts) { fputs("morrow: out of memory\n", stderr); exit(1); }
                }
                parts[count++] = (Part){start, end};
            }
        } else {
            if (count == cap) {
                cap = cap ? cap * 2 : 8;
                parts = (Part *)realloc(parts, cap * sizeof(*parts));
                if (!parts) { fputs("morrow: out of memory\n", stderr); exit(1); }
            }
            parts[count++] = (Part){start, end};
        }
    }
    char sep = m_rt_path_separator_char();
    MBuf out = {0};
    if (prefix > 0) m_buf_push(&out, data, prefix);
#ifdef _WIN32
    if (prefix > 0 && rooted) m_buf_push(&out, &sep, 1);
#else
    (void)sep;
#endif
    if (rooted) m_buf_push(&out, &sep, 1);
    for (size_t k = 0; k < count; k++) {
        if (k > 0) m_buf_push(&out, &sep, 1);
        m_buf_push(&out, data + parts[k].start, parts[k].end - parts[k].start);
    }
    free(parts);
    if (out.len == 0) {
        m_buf_push(&out, ".", 1);
    }
    MStr *result = m_text_n(out.data ? out.data : "", out.len);
    free(out.data);
    return result;
}

static bool m_rt_path_is_absolute(MStr *path) {
    return m_rt_path_str_is_absolute(path->data, path->len);
}

static MStr *m_rt_path_resolve(MStr *base, MStr *path) {
    if (m_rt_path_is_absolute(path)) return m_rt_path_normalize(path);
    MStr *joined = m_rt_path_join(base, path);
    return m_rt_path_normalize(joined);
}

static bool m_rt_path_parent(MStr *path, MStr **out) {
    size_t count = 0, prefix = 0;
    MRtPathComponent *components = m_rt_path_components_raw(path->data, path->len, &count, &prefix);
    if (count == 0) {
        free(components);
        return false;
    }
    MRtPathComponent last = components[count - 1];
    if (last.root) {
        free(components);
        return false;
    }
    size_t root_len = 0;
    if (components[0].root) root_len = prefix > 0 ? prefix + 1 : 1;
    size_t end = last.start;
    while (end > root_len && m_rt_path_is_sep(path->data[end - 1])) end--;
    if (end < root_len) end = root_len;
    if (end == 0) {
        free(components);
        return false;
    }
    *out = m_text_n(path->data, end);
    free(components);
    return true;
}

static bool m_rt_path_file_name(MStr *path, MStr **out) {
    size_t count = 0, prefix = 0;
    MRtPathComponent *components = m_rt_path_components_raw(path->data, path->len, &count, &prefix);
    if (count == 0) {
        free(components);
        return false;
    }
    MRtPathComponent last = components[count - 1];
    if (last.root || last.parent) {
        free(components);
        return false;
    }
    *out = m_text_n(path->data + last.start, last.end - last.start);
    free(components);
    return true;
}

static bool m_rt_path_file_stem(MStr *path, MStr **out) {
    MStr *name = NULL;
    if (!m_rt_path_file_name(path, &name)) return false;
    const char *dot = NULL;
    for (size_t i = name->len; i > 0; i--) {
        if (name->data[i - 1] == '.') {
            dot = name->data + i - 1;
            break;
        }
    }
    if (!dot) {
        *out = name;
        return true;
    }
    size_t before = (size_t)(dot - name->data);
    if (before == 0) {
        *out = name;
        return true;
    }
    *out = m_text_n(name->data, before);
    return true;
}

static bool m_rt_path_extension(MStr *path, MStr **out) {
    MStr *name = NULL;
    if (!m_rt_path_file_name(path, &name)) return false;
    const char *dot = NULL;
    for (size_t i = name->len; i > 0; i--) {
        if (name->data[i - 1] == '.') {
            dot = name->data + i - 1;
            break;
        }
    }
    if (!dot) return false;
    size_t at = (size_t)(dot - name->data);
    if (at == 0) return false;
    *out = m_text_n(name->data + at + 1, name->len - at - 1);
    return true;
}

static MStrList m_rt_path_components(MStr *path) {
    MStrList list;
    memset(&list, 0, sizeof(list));
    size_t count = 0, prefix = 0;
    MRtPathComponent *components = m_rt_path_components_raw(path->data, path->len, &count, &prefix);
    for (size_t i = 0; i < count; i++) {
        if (components[i].root) {
            char sep = m_rt_path_separator_char();
            m_text_list_push_native(&list, m_text_n(&sep, 1));
        } else {
            m_text_list_push_native(&list, m_text_n(path->data + components[i].start,
                                                    components[i].end - components[i].start));
        }
    }
    free(components);
    return list;
}

static MStr *m_rt_path_separator(void) {
    char sep = m_rt_path_separator_char();
    return m_text_n(&sep, 1);
}

/* ------------------------------------------------------------------------- */
/* Filesystem                                                                */
/* ------------------------------------------------------------------------- */

static bool m_rt_fs_read_all_bytes(const char *path, unsigned char **data_out, size_t *len_out, MRtIoError *error) {
    m_rt_io_clear(error);
    FILE *file = fopen(path, "rb");
    if (!file) {
        m_rt_io_set_errno(error, errno);
        return false;
    }
    MBuf buffer = {0};
    unsigned char chunk[8192];
    for (;;) {
        size_t read = fread(chunk, 1, sizeof(chunk), file);
        if (read > 0) m_buf_push(&buffer, (const char *)chunk, read);
        if (read < sizeof(chunk)) {
            if (ferror(file)) {
                int code = errno;
                fclose(file);
                free(buffer.data);
                m_rt_io_set_errno(error, code);
                return false;
            }
            break;
        }
    }
    fclose(file);
    if (len_out) *len_out = buffer.len;
    if (data_out) *data_out = (unsigned char *)buffer.data;
    else free(buffer.data);
    return true;
}

static bool m_rt_fs_read_text(MStr *path, MStr **out, MRtIoError *error) {
    unsigned char *data = NULL;
    size_t len = 0;
    if (!m_rt_fs_read_all_bytes(path->data, &data, &len, error)) return false;
    if (!m_rt_utf8_valid((const char *)data, len)) {
        free(data);
        m_rt_io_set_other(error, "stream did not contain valid UTF-8");
        return false;
    }
    *out = m_text_n(data ? (const char *)data : "", len);
    free(data);
    return true;
}

static bool m_rt_fs_write_bytes_raw_impl(const char *path, const char *data, size_t len, bool append, MRtIoError *error) {
    m_rt_io_clear(error);
    FILE *file = fopen(path, append ? "ab" : "wb");
    if (!file) {
        m_rt_io_set_errno(error, errno);
        return false;
    }
    bool ok = true;
    errno = 0;
    if (len > 0 && fwrite(data, 1, len, file) != len) {
        int code = errno;
        m_rt_io_set_errno(error, code ? code : EIO);
        ok = false;
    }
    if (fclose(file) != 0 && ok) {
        m_rt_io_set_errno(error, errno);
        ok = false;
    }
    return ok;
}

static bool m_rt_fs_write_text(MStr *path, MStr *text, MRtIoError *error) {
    return m_rt_fs_write_bytes_raw_impl(path->data, text->data, text->len, false, error);
}

static bool m_rt_fs_append_text(MStr *path, MStr *text, MRtIoError *error) {
    return m_rt_fs_write_bytes_raw_impl(path->data, text->data, text->len, true, error);
}

static MIntList m_rt_bytes_to_int_list(const unsigned char *data, size_t len) {
    MIntList list;
    list.len = len;
    list.items = NULL;
    if (len) {
        list.items = (int64_t *)malloc(len * sizeof(int64_t));
        if (!list.items) { fputs("morrow: out of memory\n", stderr); exit(1); }
        for (size_t i = 0; i < len; i++) list.items[i] = (int64_t)data[i];
    }
    return list;
}

static bool m_rt_int_list_to_bytes_validated(MIntList list, const char *label, unsigned char **out, size_t *len_out, MRtIoError *error) {
    unsigned char *bytes = NULL;
    if (list.len) {
        bytes = (unsigned char *)malloc(list.len);
        if (!bytes) { fputs("morrow: out of memory\n", stderr); exit(1); }
    }
    for (size_t i = 0; i < list.len; i++) {
        int64_t value = list.items[i];
        if (value < 0 || value > 255) {
            free(bytes);
            char message[160];
            (void)label;
            snprintf(message, sizeof(message), "byte value %" PRId64 " is out of range at index %zu",
                     value, i);
            m_rt_io_set_other(error, message);
            return false;
        }
        bytes[i] = (unsigned char)value;
    }
    *out = bytes;
    *len_out = list.len;
    return true;
}

static bool m_rt_fs_read_bytes(MStr *path, MIntList *out, MRtIoError *error) {
    unsigned char *data = NULL;
    size_t len = 0;
    if (!m_rt_fs_read_all_bytes(path->data, &data, &len, error)) return false;
    *out = m_rt_bytes_to_int_list(data, len);
    free(data);
    return true;
}

/* `Fs.writeBytes` validates each element is a byte value 0..255. */
static bool m_rt_fs_write_bytes(MStr *path, MIntList bytes, MRtIoError *error) {
    m_rt_io_clear(error);
    unsigned char *data = NULL;
    size_t len = 0;
    if (!m_rt_int_list_to_bytes_validated(bytes, "fs.writeBytes", &data, &len, error)) return false;
    bool ok = m_rt_fs_write_bytes_raw_impl(path->data, (const char *)data, len, false, error);
    free(data);
    return ok;
}

/* `std.fs.writeBytes` converts integer elements to bytes with a truncating
   cast in the interpreter. */
static bool m_rt_fs_write_bytes_raw(MStr *path, MIntList bytes, MRtIoError *error) {
    m_rt_io_clear(error);
    unsigned char *data = NULL;
    if (bytes.len) {
        data = (unsigned char *)malloc(bytes.len);
        if (!data) { fputs("morrow: out of memory\n", stderr); exit(1); }
        for (size_t i = 0; i < bytes.len; i++) data[i] = (unsigned char)bytes.items[i];
    }
    bool ok = m_rt_fs_write_bytes_raw_impl(path->data, (const char *)data, bytes.len, false, error);
    free(data);
    return ok;
}

static bool m_rt_fs_exists(MStr *path) {
#ifdef _WIN32
    struct _stat64 st;
    return _stat64(path->data, &st) == 0;
#else
    struct stat st;
    return stat(path->data, &st) == 0;
#endif
}

static bool m_rt_fs_is_file(MStr *path) {
#ifdef _WIN32
    struct _stat64 st;
    return _stat64(path->data, &st) == 0 && (st.st_mode & _S_IFREG) != 0;
#else
    struct stat st;
    return stat(path->data, &st) == 0 && S_ISREG(st.st_mode);
#endif
}

static bool m_rt_fs_is_dir(MStr *path) {
#ifdef _WIN32
    struct _stat64 st;
    return _stat64(path->data, &st) == 0 && (st.st_mode & _S_IFDIR) != 0;
#else
    struct stat st;
    return stat(path->data, &st) == 0 && S_ISDIR(st.st_mode);
#endif
}

static bool m_rt_fs_is_symlink(MStr *path) {
#ifdef _WIN32
    DWORD attributes = GetFileAttributesA(path->data);
    return attributes != INVALID_FILE_ATTRIBUTES && (attributes & FILE_ATTRIBUTE_REPARSE_POINT) != 0;
#else
    struct stat st;
    return lstat(path->data, &st) == 0 && S_ISLNK(st.st_mode);
#endif
}

static bool m_rt_fs_is_read_only(MStr *path) {
#ifdef _WIN32
    DWORD attributes = GetFileAttributesA(path->data);
    return attributes != INVALID_FILE_ATTRIBUTES && (attributes & FILE_ATTRIBUTE_READONLY) != 0;
#else
    struct stat st;
    if (stat(path->data, &st) != 0) return false;
    return (st.st_mode & 0222) == 0;
#endif
}

static bool m_rt_fs_create_dir(MStr *path, MRtIoError *error) {
    m_rt_io_clear(error);
#ifdef _WIN32
    if (_mkdir(path->data) != 0) {
        m_rt_io_set_errno(error, errno);
        return false;
    }
#else
    if (mkdir(path->data, 0777) != 0) {
        m_rt_io_set_errno(error, errno);
        return false;
    }
#endif
    return true;
}

static bool m_rt_fs_create_dir_all(MStr *path, MRtIoError *error) {
    m_rt_io_clear(error);
    if (path->len == 0) {
        m_rt_io_set_errno(error, ENOENT);
        return false;
    }
    MStr *normalized = m_rt_path_normalize(path);
    if (m_rt_fs_is_dir(normalized)) return true;
    char *buffer = (char *)malloc(normalized->len + 1);
    if (!buffer) { fputs("morrow: out of memory\n", stderr); exit(1); }
    memcpy(buffer, normalized->data, normalized->len);
    buffer[normalized->len] = '\0';
    for (size_t i = 1; i <= normalized->len; i++) {
        bool at_sep = i == normalized->len || m_rt_path_is_sep(buffer[i]);
        if (!at_sep) continue;
        char saved = buffer[i];
        buffer[i] = '\0';
#ifdef _WIN32
        if (buffer[1] == ':' && i <= 2) {
            buffer[i] = saved;
            continue;
        }
#endif
        if (buffer[0] != '\0') {
#ifdef _WIN32
            if (_mkdir(buffer) != 0 && errno != EEXIST) {
                int code = errno;
                free(buffer);
                m_rt_io_set_errno(error, code);
                return false;
            }
#else
            if (mkdir(buffer, 0777) != 0 && errno != EEXIST) {
                int code = errno;
                free(buffer);
                m_rt_io_set_errno(error, code);
                return false;
            }
#endif
        }
        buffer[i] = saved;
    }
    free(buffer);
    if (!m_rt_fs_is_dir(normalized)) {
        m_rt_io_set_other(error, "could not create directory");
        return false;
    }
    return true;
}

static bool m_rt_fs_remove_file(MStr *path, MRtIoError *error) {
    m_rt_io_clear(error);
#ifdef _WIN32
    if (_unlink(path->data) != 0) {
#else
    if (unlink(path->data) != 0) {
#endif
        m_rt_io_set_errno(error, errno);
        return false;
    }
    return true;
}

static bool m_rt_fs_remove_dir(MStr *path, MRtIoError *error) {
    m_rt_io_clear(error);
#ifdef _WIN32
    if (_rmdir(path->data) != 0) {
#else
    if (rmdir(path->data) != 0) {
#endif
        m_rt_io_set_errno(error, errno);
        return false;
    }
    return true;
}

static bool m_rt_fs_remove_dir_all_impl(const char *path, MRtIoError *error) {
#ifdef _WIN32
    DWORD attributes = GetFileAttributesA(path);
    if (attributes == INVALID_FILE_ATTRIBUTES) {
        m_rt_io_set_errno(error, errno);
        return false;
    }
    if ((attributes & FILE_ATTRIBUTE_DIRECTORY) == 0 || (attributes & FILE_ATTRIBUTE_REPARSE_POINT) != 0) {
        if (_unlink(path) != 0) {
            m_rt_io_set_errno(error, errno);
            return false;
        }
        return true;
    }
    char pattern[PATH_MAX];
    snprintf(pattern, sizeof(pattern), "%s\\*", path);
    WIN32_FIND_DATAA entry;
    HANDLE find = FindFirstFileA(pattern, &entry);
    if (find != INVALID_HANDLE_VALUE) {
        do {
            if (strcmp(entry.cFileName, ".") == 0 || strcmp(entry.cFileName, "..") == 0) continue;
            char child[PATH_MAX];
            snprintf(child, sizeof(child), "%s\\%s", path, entry.cFileName);
            if (!m_rt_fs_remove_dir_all_impl(child, error)) {
                FindClose(find);
                return false;
            }
        } while (FindNextFileA(find, &entry));
        FindClose(find);
    }
    if (_rmdir(path) != 0) {
        m_rt_io_set_errno(error, errno);
        return false;
    }
    return true;
#else
    struct stat st;
    if (lstat(path, &st) != 0) {
        m_rt_io_set_errno(error, errno);
        return false;
    }
    if (!S_ISDIR(st.st_mode)) {
        if (unlink(path) != 0) {
            m_rt_io_set_errno(error, errno);
            return false;
        }
        return true;
    }
    DIR *directory = opendir(path);
    if (!directory) {
        m_rt_io_set_errno(error, errno);
        return false;
    }
    struct dirent *entry;
    while ((entry = readdir(directory)) != NULL) {
        if (strcmp(entry->d_name, ".") == 0 || strcmp(entry->d_name, "..") == 0) continue;
        MBuf child = {0};
        m_buf_push(&child, path, strlen(path));
        m_buf_push(&child, "/", 1);
        m_buf_push(&child, entry->d_name, strlen(entry->d_name));
        m_buf_push(&child, "\0", 1);
        bool ok = m_rt_fs_remove_dir_all_impl(child.data, error);
        free(child.data);
        if (!ok) {
            closedir(directory);
            return false;
        }
    }
    closedir(directory);
    if (rmdir(path) != 0) {
        m_rt_io_set_errno(error, errno);
        return false;
    }
    return true;
#endif
}

static bool m_rt_fs_remove_dir_all(MStr *path, MRtIoError *error) {
    m_rt_io_clear(error);
    if (!m_rt_fs_exists(path)) {
        m_rt_io_set_kind(error, MR_RT_IO_NOT_FOUND, NULL);
        return false;
    }
    return m_rt_fs_remove_dir_all_impl(path->data, error);
}

static bool m_rt_fs_copy(MStr *from, MStr *to, MRtIoError *error) {
    m_rt_io_clear(error);
    unsigned char *data = NULL;
    size_t len = 0;
    if (!m_rt_fs_read_all_bytes(from->data, &data, &len, error)) return false;
    bool ok = m_rt_fs_write_bytes_raw_impl(to->data, data ? (const char *)data : "", len, false, error);
    free(data);
    return ok;
}

static bool m_rt_fs_rename(MStr *from, MStr *to, MRtIoError *error) {
    m_rt_io_clear(error);
#ifdef _WIN32
    if (!MoveFileExA(from->data, to->data, MOVEFILE_REPLACE_EXISTING)) {
        m_rt_io_set_errno(error, errno);
        return false;
    }
#else
    if (rename(from->data, to->data) != 0) {
        m_rt_io_set_errno(error, errno);
        return false;
    }
#endif
    return true;
}

static bool m_rt_fs_symlink(MStr *target, MStr *link, MRtIoError *error) {
    m_rt_io_clear(error);
#ifdef _WIN32
    if (!CreateSymbolicLinkA(link->data, target->data, 0)) {
        m_rt_io_set_other(error, "symlinks are not supported on this platform");
        return false;
    }
#else
    if (symlink(target->data, link->data) != 0) {
        m_rt_io_set_errno(error, errno);
        return false;
    }
#endif
    return true;
}

static bool m_rt_fs_set_read_only(MStr *path, bool read_only, MRtIoError *error) {
    m_rt_io_clear(error);
#ifdef _WIN32
    DWORD attributes = GetFileAttributesA(path->data);
    if (attributes == INVALID_FILE_ATTRIBUTES) {
        m_rt_io_set_errno(error, errno);
        return false;
    }
    if (read_only) attributes |= FILE_ATTRIBUTE_READONLY;
    else attributes &= ~(DWORD)FILE_ATTRIBUTE_READONLY;
    if (!SetFileAttributesA(path->data, attributes)) {
        m_rt_io_set_errno(error, errno);
        return false;
    }
    return true;
#else
    struct stat st;
    if (stat(path->data, &st) != 0) {
        m_rt_io_set_errno(error, errno);
        return false;
    }
    mode_t mode = st.st_mode;
    if (read_only) {
        mode &= (mode_t)~0222;
    } else if ((mode & 0200) == 0) {
        mode |= 0200;
    }
    if (chmod(path->data, mode) != 0) {
        m_rt_io_set_errno(error, errno);
        return false;
    }
    return true;
#endif
}

static bool m_rt_fs_size(MStr *path, int64_t *out, MRtIoError *error) {
    m_rt_io_clear(error);
#ifdef _WIN32
    struct _stat64 st;
    if (_stat64(path->data, &st) != 0) {
#else
    struct stat st;
    if (stat(path->data, &st) != 0) {
#endif
        m_rt_io_set_errno(error, errno);
        return false;
    }
    *out = (int64_t)st.st_size;
    return true;
}

static bool m_rt_fs_modified_millis(MStr *path, int64_t *out, MRtIoError *error) {
    m_rt_io_clear(error);
#ifdef _WIN32
    struct _stat64 st;
    if (_stat64(path->data, &st) != 0) {
#else
    struct stat st;
    if (stat(path->data, &st) != 0) {
#endif
        m_rt_io_set_errno(error, errno);
        return false;
    }
    *out = (int64_t)st.st_mtime * INT64_C(1000);
    return true;
}

static bool m_rt_fs_read_link(MStr *path, MStr **out, MRtIoError *error) {
    m_rt_io_clear(error);
#ifdef _WIN32
    (void)path;
    (void)out;
    m_rt_io_set_other(error, "symlinks are not supported on this platform");
    return false;
#else
    size_t cap = 256;
    char *buffer = NULL;
    for (;;) {
        buffer = (char *)realloc(buffer, cap);
        if (!buffer) { fputs("morrow: out of memory\n", stderr); exit(1); }
        ssize_t length = readlink(path->data, buffer, cap);
        if (length < 0) {
            int code = errno;
            free(buffer);
            m_rt_io_set_errno(error, code);
            return false;
        }
        if ((size_t)length < cap) {
            *out = m_text_n(buffer, (size_t)length);
            free(buffer);
            return true;
        }
        cap *= 2;
    }
#endif
}

static int m_rt_cmp_text_ptr(const void *left, const void *right) {
    MStr *a = *(MStr *const *)left;
    MStr *b = *(MStr *const *)right;
    size_t shared = a->len < b->len ? a->len : b->len;
    int order = shared ? memcmp(a->data, b->data, shared) : 0;
    if (order != 0) return order;
    return a->len < b->len ? -1 : (a->len > b->len ? 1 : 0);
}

static MStrList m_rt_text_list_sort(MStrList list) {
    if (list.len > 1) qsort(list.items, list.len, sizeof(MStr *), m_rt_cmp_text_ptr);
    return list;
}

static bool m_rt_fs_list_dir(MStr *path, MStrList *out, MRtIoError *error) {
    m_rt_io_clear(error);
    MStrList list;
    memset(&list, 0, sizeof(list));
#ifdef _WIN32
    char pattern[PATH_MAX];
    snprintf(pattern, sizeof(pattern), "%s\\*", path->data);
    WIN32_FIND_DATAA entry;
    HANDLE find = FindFirstFileA(pattern, &entry);
    if (find == INVALID_HANDLE_VALUE) {
        m_rt_io_set_errno(error, errno);
        return false;
    }
    do {
        if (strcmp(entry.cFileName, ".") == 0 || strcmp(entry.cFileName, "..") == 0) continue;
        m_text_list_push_native(&list, m_text(entry.cFileName));
    } while (FindNextFileA(find, &entry));
    FindClose(find);
#else
    struct stat st;
    if (stat(path->data, &st) != 0) {
        m_rt_io_set_errno(error, errno);
        return false;
    }
    if (!S_ISDIR(st.st_mode)) {
        m_rt_io_set_kind(error, MR_RT_IO_NOT_FOUND, NULL);
        return false;
    }
    DIR *directory = opendir(path->data);
    if (!directory) {
        m_rt_io_set_errno(error, errno);
        return false;
    }
    struct dirent *entry;
    while ((entry = readdir(directory)) != NULL) {
        if (strcmp(entry->d_name, ".") == 0 || strcmp(entry->d_name, "..") == 0) continue;
        m_text_list_push_native(&list, m_text(entry->d_name));
    }
    closedir(directory);
#endif
    *out = m_rt_text_list_sort(list);
    return true;
}

static MStr *m_rt_text_join_slash(MStr *left, MStr *right) {
    if (left->len == 0) return m_rt_mstr_copy(right);
    MBuf out = {0};
    m_buf_push(&out, left->data, left->len);
    m_buf_push(&out, "/", 1);
    m_buf_push(&out, right->data, right->len);
    MStr *result = m_text_n(out.data ? out.data : "", out.len);
    free(out.data);
    return result;
}

static bool m_rt_fs_walk(MStr *path, MStrList *out, MRtIoError *error) {
    m_rt_io_clear(error);
    MStrList list;
    memset(&list, 0, sizeof(list));
    MStr *normalized = m_rt_path_normalize(path);
    if (!m_rt_fs_is_dir(normalized)) {
        m_rt_io_set_kind(error, MR_RT_IO_NOT_FOUND, NULL);
        return false;
    }
    /* Depth-first walk with sorted entries at each level; relative to `path`,
       forward slashes. */
    MStrList pending;
    memset(&pending, 0, sizeof(pending));
    if (!m_rt_fs_list_dir(normalized, &pending, error)) return false;
    typedef struct Frame { MStr *rel; size_t index; MStrList entries; } Frame;
    Frame *stack = NULL;
    size_t depth = 0, cap = 0;
    cap = 1;
    stack = (Frame *)malloc(cap * sizeof(Frame));
    stack[0].rel = m_text("");
    stack[0].entries = pending;
    stack[0].index = 0;
    depth = 1;
    while (depth > 0) {
        Frame *frame = &stack[depth - 1];
        if (frame->index >= frame->entries.len) {
            depth--;
            continue;
        }
        MStr *name = frame->entries.items[frame->index++];
        MStr *relative = frame->rel->len == 0 ? m_rt_mstr_copy(name) : m_rt_text_join_slash(frame->rel, name);
        m_text_list_push_native(&list, relative);
        MStr *full = m_rt_path_join(normalized, relative);
        if (m_rt_fs_is_dir(full) && !m_rt_fs_is_symlink(full)) {
            MStrList children;
            memset(&children, 0, sizeof(children));
            if (!m_rt_fs_list_dir(full, &children, error)) {
                free(stack);
                return false;
            }
            if (depth == cap) {
                cap *= 2;
                stack = (Frame *)realloc(stack, cap * sizeof(Frame));
                if (!stack) { fputs("morrow: out of memory\n", stderr); exit(1); }
            }
            stack[depth].rel = relative;
            stack[depth].entries = children;
            stack[depth].index = 0;
            depth++;
        }
    }
    free(stack);
    *out = list;
    return true;
}


/* ------------------------------------------------------------------------- */
/* Console I/O (`std.io`)                                                    */
/* ------------------------------------------------------------------------- */

static void m_rt_stdout_write(MStr *text) {
    if (text && text->len) fwrite(text->data, 1, text->len, stdout);
}

static void m_rt_stdout_writeln(MStr *text) {
    if (text && text->len) fwrite(text->data, 1, text->len, stdout);
    fputc('\n', stdout);
}

static void m_rt_stderr_write(MStr *text) {
    if (text && text->len) fwrite(text->data, 1, text->len, stderr);
}

static void m_rt_stderr_writeln(MStr *text) {
    if (text && text->len) fwrite(text->data, 1, text->len, stderr);
    fputc('\n', stderr);
}

static void m_rt_stdout_flush(void) {
    fflush(stdout);
}

static bool m_rt_read_stdin_line_raw(MStr **out) {
    fflush(stdout);
    MBuf buffer = {0};
    int c;
    bool any = false;
    while ((c = fgetc(stdin)) != EOF) {
        any = true;
        char ch = (char)c;
        m_buf_push(&buffer, &ch, 1);
        if (c == '\n') break;
    }
    if (!any) {
        free(buffer.data);
        *out = NULL;
        return false;
    }
    *out = m_text_n(buffer.data ? buffer.data : "", buffer.len);
    free(buffer.data);
    return true;
}

static MStr *m_rt_io_read_line(bool *present) {
    MStr *line = NULL;
    if (!m_rt_read_stdin_line_raw(&line)) {
        if (present) *present = false;
        return NULL;
    }
    if (present) *present = true;
    return m_rt_strip_line_ending(line);
}

static MStr *m_rt_io_read_all(void) {
    fflush(stdout);
    MBuf buffer = {0};
    char chunk[8192];
    for (;;) {
        size_t read = fread(chunk, 1, sizeof(chunk), stdin);
        if (read > 0) m_buf_push(&buffer, chunk, read);
        if (read < sizeof(chunk)) break;
    }
    MStr *text = m_text_n(buffer.data ? buffer.data : "", buffer.len);
    free(buffer.data);
    return text;
}

static bool m_rt_io_input(MStr *prompt, MStr **out) {
    if (prompt) m_rt_stdout_write(prompt);
    fflush(stdout);
    MStr *line = NULL;
    if (!m_rt_read_stdin_line_raw(&line)) return false;
    *out = m_rt_strip_line_ending(line);
    return true;
}

static MStr *m_rt_io_ask(MStr *prompt) {
    MStr *out = NULL;
    if (!m_rt_io_input(prompt, &out)) return m_text("");
    return out;
}

/* ------------------------------------------------------------------------- */
/* File handles, buffered readers and writers                                */
/* ------------------------------------------------------------------------- */

typedef struct MRFile {
    FILE *stream;
    int mode; /* 0 read, 1 write, 2 append */
    bool closed;
} MRFile;

static void m_rt_file_destroy(MRFile *file) {
    if (!file) return;
    if (file->stream) fclose(file->stream);
    free(file);
}

static bool m_rt_file_open_read(MStr *path, MRFile **out, MRtIoError *error) {
    m_rt_io_clear(error);
    FILE *stream = fopen(path->data, "rb");
    if (!stream) {
        m_rt_io_set_errno(error, errno);
        return false;
    }
    MRFile *file = (MRFile *)malloc(sizeof(MRFile));
    if (!file) { fputs("morrow: out of memory\n", stderr); exit(1); }
    file->stream = stream;
    file->mode = 0;
    file->closed = false;
    *out = file;
    return true;
}

static bool m_rt_file_open_write(MStr *path, MRFile **out, MRtIoError *error) {
    m_rt_io_clear(error);
    FILE *stream = fopen(path->data, "wb");
    if (!stream) {
        m_rt_io_set_errno(error, errno);
        return false;
    }
    MRFile *file = (MRFile *)malloc(sizeof(MRFile));
    if (!file) { fputs("morrow: out of memory\n", stderr); exit(1); }
    file->stream = stream;
    file->mode = 1;
    file->closed = false;
    *out = file;
    return true;
}

static bool m_rt_file_open_append(MStr *path, MRFile **out, MRtIoError *error) {
    m_rt_io_clear(error);
    FILE *stream = fopen(path->data, "ab");
    if (!stream) {
        m_rt_io_set_errno(error, errno);
        return false;
    }
    MRFile *file = (MRFile *)malloc(sizeof(MRFile));
    if (!file) { fputs("morrow: out of memory\n", stderr); exit(1); }
    file->stream = stream;
    file->mode = 2;
    file->closed = false;
    *out = file;
    return true;
}

static bool m_rt_file_is_closed(MRFile *file) {
    return !file || file->closed || !file->stream;
}

/* Returns 1 for a line (raw, including the line ending), 0 at end of file,
   and -1 on error. */
static int m_rt_file_read_line_raw(MRFile *file, MStr **out, MRtIoError *error) {
    m_rt_io_clear(error);
    if (m_rt_file_is_closed(file)) {
        m_rt_io_set_other(error, "the file is closed");
        return -1;
    }
    if (file->mode != 0) {
        m_rt_io_set_other(error, "file was not opened for reading");
        return -1;
    }
    MBuf buffer = {0};
    int c;
    bool any = false;
    while ((c = fgetc(file->stream)) != EOF) {
        any = true;
        char ch = (char)c;
        m_buf_push(&buffer, &ch, 1);
        if (c == '\n') break;
    }
    if (!any) {
        free(buffer.data);
        if (ferror(file->stream)) {
            m_rt_io_set_errno(error, errno);
            return -1;
        }
        *out = NULL;
        return 0;
    }
    *out = m_text_n(buffer.data ? buffer.data : "", buffer.len);
    free(buffer.data);
    return 1;
}

static int m_rt_file_read_line(MRFile *file, MStr **out, MRtIoError *error) {
    MStr *line = NULL;
    int status = m_rt_file_read_line_raw(file, &line, error);
    if (status != 1) return status;
    *out = m_rt_strip_line_ending(line);
    return 1;
}

static bool m_rt_file_read_all(MRFile *file, MStr **out, MRtIoError *error) {
    m_rt_io_clear(error);
    if (m_rt_file_is_closed(file)) {
        m_rt_io_set_other(error, "the file is closed");
        return false;
    }
    if (file->mode != 0) {
        m_rt_io_set_other(error, "file was not opened for reading");
        return false;
    }
    MBuf buffer = {0};
    char chunk[8192];
    for (;;) {
        size_t read = fread(chunk, 1, sizeof(chunk), file->stream);
        if (read > 0) m_buf_push(&buffer, chunk, read);
        if (read < sizeof(chunk)) {
            if (ferror(file->stream)) {
                int code = errno;
                free(buffer.data);
                m_rt_io_set_errno(error, code);
                return false;
            }
            break;
        }
    }
    if (!m_rt_utf8_valid(buffer.data ? buffer.data : "", buffer.len)) {
        free(buffer.data);
        m_rt_io_set_other(error, "stream did not contain valid UTF-8");
        return false;
    }
    *out = m_text_n(buffer.data ? buffer.data : "", buffer.len);
    free(buffer.data);
    return true;
}

static bool m_rt_file_read_bytes(MRFile *file, int64_t max, MIntList *out, MRtIoError *error) {
    m_rt_io_clear(error);
    if (m_rt_file_is_closed(file)) {
        m_rt_io_set_other(error, "the file is closed");
        return false;
    }
    if (file->mode != 0) {
        m_rt_io_set_other(error, "file was not opened for reading");
        return false;
    }
    if (max < 0) {
        m_rt_io_set_other(error, "read count must be non-negative");
        return false;
    }
    size_t wanted = (uint64_t)max > (uint64_t)SIZE_MAX ? SIZE_MAX : (size_t)max;
    if (wanted == 0) {
        out->len = 0;
        out->items = NULL;
        return true;
    }
    unsigned char *buffer = (unsigned char *)malloc(wanted);
    if (!buffer) { fputs("morrow: out of memory\n", stderr); exit(1); }
    size_t read = fread(buffer, 1, wanted, file->stream);
    if (read < wanted && ferror(file->stream)) {
        int code = errno;
        free(buffer);
        m_rt_io_set_errno(error, code);
        return false;
    }
    *out = m_rt_bytes_to_int_list(buffer, read);
    free(buffer);
    return true;
}

static bool m_rt_file_write_impl(MRFile *file, const char *data, size_t len, MRtIoError *error) {
    m_rt_io_clear(error);
    if (m_rt_file_is_closed(file)) {
        m_rt_io_set_other(error, "the file is closed");
        return false;
    }
    if (file->mode == 0) {
        m_rt_io_set_other(error, "file was not opened for writing");
        return false;
    }
    errno = 0;
    if (len > 0 && fwrite(data, 1, len, file->stream) != len) {
        m_rt_io_set_errno(error, errno ? errno : EIO);
        return false;
    }
    return true;
}

static bool m_rt_file_write(MRFile *file, MStr *text, MRtIoError *error) {
    return m_rt_file_write_impl(file, text->data, text->len, error);
}

static bool m_rt_file_write_line(MRFile *file, MStr *text, MRtIoError *error) {
    if (!m_rt_file_write_impl(file, text->data, text->len, error)) return false;
    return m_rt_file_write_impl(file, "\n", 1, error);
}

static bool m_rt_file_write_bytes(MRFile *file, MIntList bytes, MRtIoError *error) {
    m_rt_io_clear(error);
    unsigned char *data = NULL;
    size_t len = 0;
    if (!m_rt_int_list_to_bytes_validated(bytes, "File.writeBytes", &data, &len, error)) return false;
    bool ok = m_rt_file_write_impl(file, (const char *)data, len, error);
    free(data);
    return ok;
}

static bool m_rt_file_write_bytes_raw(MRFile *file, MIntList bytes, MRtIoError *error) {
    m_rt_io_clear(error);
    unsigned char *data = NULL;
    if (bytes.len) {
        data = (unsigned char *)malloc(bytes.len);
        if (!data) { fputs("morrow: out of memory\n", stderr); exit(1); }
        for (size_t i = 0; i < bytes.len; i++) data[i] = (unsigned char)bytes.items[i];
    }
    bool ok = m_rt_file_write_impl(file, (const char *)data, bytes.len, error);
    free(data);
    return ok;
}

static bool m_rt_file_flush(MRFile *file, MRtIoError *error) {
    m_rt_io_clear(error);
    if (m_rt_file_is_closed(file)) {
        m_rt_io_set_other(error, "the file is closed");
        return false;
    }
    if (file->mode == 0) {
        m_rt_io_set_other(error, "file was not opened for writing");
        return false;
    }
    if (fflush(file->stream) != 0) {
        m_rt_io_set_errno(error, errno);
        return false;
    }
    return true;
}

static bool m_rt_file_close(MRFile *file, MRtIoError *error) {
    m_rt_io_clear(error);
    if (m_rt_file_is_closed(file)) {
        m_rt_io_set_other(error, "the file is closed");
        return false;
    }
    bool ok = true;
    if (file->mode != 0 && fflush(file->stream) != 0) {
        m_rt_io_set_errno(error, errno);
        ok = false;
    }
    if (fclose(file->stream) != 0 && ok) {
        m_rt_io_set_errno(error, errno);
        ok = false;
    }
    file->stream = NULL;
    file->closed = true;
    return ok;
}

typedef struct MRtReader {
    MRFile *file;
    char *data;
    size_t len;
    size_t pos;
    bool memory;
    bool closed;
} MRtReader;

typedef struct MRtWriter {
    MRFile *file;
    MBuf buffer;
    bool memory;
    bool closed;
} MRtWriter;

static MRtReader *m_rt_reader_from_file(MRFile *file) {
    MRtReader *reader = (MRtReader *)calloc(1, sizeof(MRtReader));
    if (!reader) { fputs("morrow: out of memory\n", stderr); exit(1); }
    reader->file = file;
    return reader;
}

static MRtReader *m_rt_reader_memory(MStr *text) {
    MRtReader *reader = (MRtReader *)calloc(1, sizeof(MRtReader));
    if (!reader) { fputs("morrow: out of memory\n", stderr); exit(1); }
    reader->data = (char *)malloc(text->len + 1);
    if (!reader->data) { fputs("morrow: out of memory\n", stderr); exit(1); }
    if (text->len) memcpy(reader->data, text->data, text->len);
    reader->data[text->len] = '\0';
    reader->len = text->len;
    reader->memory = true;
    return reader;
}

static int m_rt_reader_read_line(MRtReader *reader, MStr **out, MRtIoError *error) {
    m_rt_io_clear(error);
    if (!reader) {
        m_rt_io_set_other(error, "reader is closed");
        return -1;
    }
    if (reader->memory) {
        if (reader->closed) {
            m_rt_io_set_other(error, "reader is closed");
            return -1;
        }
        if (reader->pos >= reader->len) {
            *out = NULL;
            return 0;
        }
        size_t start = reader->pos;
        size_t end = start;
        while (end < reader->len && reader->data[end] != '\n') end++;
        if (end < reader->len) end++;
        reader->pos = end;
        *out = m_text_n(reader->data + start, end - start);
        return 1;
    }
    if (reader->closed || m_rt_file_is_closed(reader->file)) {
        m_rt_io_set_other(error, "reader is closed");
        return -1;
    }
    return m_rt_file_read_line_raw(reader->file, out, error);
}

static bool m_rt_reader_read_all(MRtReader *reader, MStr **out, MRtIoError *error) {
    m_rt_io_clear(error);
    if (!reader) {
        m_rt_io_set_other(error, "reader is closed");
        return false;
    }
    if (reader->memory) {
        if (reader->closed) {
            m_rt_io_set_other(error, "reader is closed");
            return false;
        }
        if (reader->pos >= reader->len) {
            *out = m_text("");
            return true;
        }
        *out = m_text_n(reader->data + reader->pos, reader->len - reader->pos);
        reader->pos = reader->len;
        return true;
    }
    if (reader->closed || m_rt_file_is_closed(reader->file)) {
        m_rt_io_set_other(error, "reader is closed");
        return false;
    }
    return m_rt_file_read_all(reader->file, out, error);
}

static bool m_rt_reader_read_bytes(MRtReader *reader, int64_t max, MIntList *out, MRtIoError *error) {
    m_rt_io_clear(error);
    if (!reader) {
        m_rt_io_set_other(error, "reader is closed");
        return false;
    }
    if (max < 0) {
        m_rt_io_set_other(error, "read count must be non-negative");
        return false;
    }
    if (reader->memory) {
        if (reader->closed) {
            m_rt_io_set_other(error, "reader is closed");
            return false;
        }
        size_t remaining = reader->len - reader->pos;
        size_t take = (uint64_t)max < (uint64_t)remaining ? (size_t)max : remaining;
        out->len = take;
        out->items = NULL;
        if (take) {
            out->items = (int64_t *)malloc(take * sizeof(int64_t));
            if (!out->items) { fputs("morrow: out of memory\n", stderr); exit(1); }
            for (size_t i = 0; i < take; i++) out->items[i] = (int64_t)(unsigned char)reader->data[reader->pos + i];
            reader->pos += take;
        }
        return true;
    }
    if (reader->closed || m_rt_file_is_closed(reader->file)) {
        m_rt_io_set_other(error, "reader is closed");
        return false;
    }
    return m_rt_file_read_bytes(reader->file, max, out, error);
}

static void m_rt_reader_close(MRtReader *reader) {
    if (!reader) return;
    reader->closed = true;
}

static bool m_rt_reader_is_closed(MRtReader *reader) {
    if (!reader) return true;
    if (reader->memory) return reader->closed;
    return reader->closed || m_rt_file_is_closed(reader->file);
}

static MRtWriter *m_rt_writer_from_file(MRFile *file) {
    MRtWriter *writer = (MRtWriter *)calloc(1, sizeof(MRtWriter));
    if (!writer) { fputs("morrow: out of memory\n", stderr); exit(1); }
    writer->file = file;
    return writer;
}

static MRtWriter *m_rt_writer_memory(void) {
    MRtWriter *writer = (MRtWriter *)calloc(1, sizeof(MRtWriter));
    if (!writer) { fputs("morrow: out of memory\n", stderr); exit(1); }
    writer->memory = true;
    return writer;
}

static bool m_rt_writer_write_impl(MRtWriter *writer, const char *data, size_t len, int64_t *written, MRtIoError *error) {
    m_rt_io_clear(error);
    if (!writer) {
        m_rt_io_set_other(error, "writer is closed");
        return false;
    }
    if (writer->memory) {
        m_buf_push(&writer->buffer, data, len);
        if (written) *written = (int64_t)len;
        return true;
    }
    if (writer->closed || m_rt_file_is_closed(writer->file)) {
        m_rt_io_set_other(error, "writer is closed");
        return false;
    }
    bool ok = m_rt_file_write_impl(writer->file, data, len, error);
    if (ok && written) *written = (int64_t)len;
    return ok;
}

static bool m_rt_writer_write(MRtWriter *writer, MStr *text, int64_t *written, MRtIoError *error) {
    return m_rt_writer_write_impl(writer, text->data, text->len, written, error);
}

static bool m_rt_writer_write_line(MRtWriter *writer, MStr *text, int64_t *written, MRtIoError *error) {
    if (!m_rt_writer_write_impl(writer, text->data, text->len, NULL, error)) return false;
    return m_rt_writer_write_impl(writer, "\n", 1, written, error);
}

static bool m_rt_writer_write_bytes(MRtWriter *writer, MIntList bytes, int64_t *written, MRtIoError *error) {
    m_rt_io_clear(error);
    unsigned char *data = NULL;
    if (bytes.len) {
        data = (unsigned char *)malloc(bytes.len);
        if (!data) { fputs("morrow: out of memory\n", stderr); exit(1); }
        for (size_t i = 0; i < bytes.len; i++) data[i] = (unsigned char)bytes.items[i];
    }
    bool ok = m_rt_writer_write_impl(writer, (const char *)data, bytes.len, written, error);
    free(data);
    return ok;
}

static bool m_rt_writer_flush(MRtWriter *writer, MRtIoError *error) {
    m_rt_io_clear(error);
    if (!writer) {
        m_rt_io_set_other(error, "writer is closed");
        return false;
    }
    if (writer->memory) return true;
    if (writer->closed || m_rt_file_is_closed(writer->file)) {
        m_rt_io_set_other(error, "writer is closed");
        return false;
    }
    return m_rt_file_flush(writer->file, error);
}

static bool m_rt_writer_close(MRtWriter *writer, MRtIoError *error) {
    m_rt_io_clear(error);
    if (!writer) {
        m_rt_io_set_other(error, "writer is closed");
        return false;
    }
    if (writer->memory) return true;
    if (writer->closed || m_rt_file_is_closed(writer->file)) {
        m_rt_io_set_other(error, "writer is closed");
        return false;
    }
    bool ok = m_rt_file_close(writer->file, error);
    writer->closed = true;
    return ok;
}

static MStr *m_rt_writer_contents(MRtWriter *writer) {
    if (writer && writer->memory) {
        return m_text_n(writer->buffer.data ? writer->buffer.data : "", writer->buffer.len);
    }
    return m_text("");
}

static int64_t m_rt_writer_byte_len(MRtWriter *writer) {
    if (writer && writer->memory) return (int64_t)writer->buffer.len;
    return 0;
}

static bool m_rt_io_copy(MRtReader *reader, MRtWriter *writer, int64_t *total, MRtIoError *error) {
    m_rt_io_clear(error);
    int64_t written_total = 0;
    for (;;) {
        MIntList chunk;
        memset(&chunk, 0, sizeof(chunk));
        if (!m_rt_reader_read_bytes(reader, 8192, &chunk, error)) return false;
        if (chunk.len == 0) break;
        int64_t written = 0;
        if (!m_rt_writer_write_bytes(writer, chunk, &written, error)) {
            free(chunk.items);
            return false;
        }
        written_total += written;
        free(chunk.items);
    }
    if (!m_rt_writer_flush(writer, error)) return false;
    if (total) *total = written_total;
    return true;
}

/* ------------------------------------------------------------------------- */
/* Embedded assets                                                           */
/* ------------------------------------------------------------------------- */

typedef struct MRtAssetEntry {
    char *name;
    const unsigned char *data;
    size_t len;
} MRtAssetEntry;

static MRtAssetEntry *m_rt_asset_entries = NULL;
static size_t m_rt_asset_count = 0;
static size_t m_rt_asset_capacity = 0;

static void m_rt_assets_register(const char *name, const unsigned char *data, size_t len) {
    if (m_rt_asset_count == m_rt_asset_capacity) {
        size_t cap = m_rt_asset_capacity ? m_rt_asset_capacity * 2 : 8;
        m_rt_asset_entries = (MRtAssetEntry *)realloc(m_rt_asset_entries, cap * sizeof(MRtAssetEntry));
        if (!m_rt_asset_entries) { fputs("morrow: out of memory\n", stderr); exit(1); }
        m_rt_asset_capacity = cap;
    }
    size_t name_len = strlen(name);
    char *copy = (char *)malloc(name_len + 1);
    if (!copy) { fputs("morrow: out of memory\n", stderr); exit(1); }
    memcpy(copy, name, name_len + 1);
    m_rt_asset_entries[m_rt_asset_count].name = copy;
    m_rt_asset_entries[m_rt_asset_count].data = data;
    m_rt_asset_entries[m_rt_asset_count].len = len;
    m_rt_asset_count++;
}

static const MRtAssetEntry *m_rt_asset_find(MStr *name) {
    for (size_t i = 0; i < m_rt_asset_count; i++) {
        size_t candidate_len = strlen(m_rt_asset_entries[i].name);
        if (candidate_len == name->len &&
            (name->len == 0 || memcmp(m_rt_asset_entries[i].name, name->data, name->len) == 0)) {
            return &m_rt_asset_entries[i];
        }
    }
    return NULL;
}

static bool m_rt_assets_exists(MStr *name) {
    return m_rt_asset_find(name) != NULL;
}

static MStrList m_rt_assets_entries(void) {
    MStrList list;
    memset(&list, 0, sizeof(list));
    for (size_t i = 0; i < m_rt_asset_count; i++) {
        m_text_list_push_native(&list, m_text(m_rt_asset_entries[i].name));
    }
    return list;
}

static bool m_rt_assets_read_text(MStr *name, MStr **out, MRtIoError *error) {
    m_rt_io_clear(error);
    const MRtAssetEntry *entry = m_rt_asset_find(name);
    if (!entry) {
        m_rt_io_set_kind(error, MR_RT_IO_NOT_FOUND, NULL);
        if (error) error->message = NULL;
        return false;
    }
    if (!m_rt_utf8_valid((const char *)entry->data, entry->len)) {
        m_rt_io_set_other(error, "asset is not valid UTF-8");
        return false;
    }
    *out = m_text_n(entry->data ? (const char *)entry->data : "", entry->len);
    return true;
}

static bool m_rt_assets_read_bytes(MStr *name, MIntList *out, MRtIoError *error) {
    m_rt_io_clear(error);
    const MRtAssetEntry *entry = m_rt_asset_find(name);
    if (!entry) {
        m_rt_io_set_kind(error, MR_RT_IO_NOT_FOUND, NULL);
        return false;
    }
    *out = m_rt_bytes_to_int_list(entry->data, entry->len);
    return true;
}

/* ------------------------------------------------------------------------- */
/* Process arguments (`Args`)                                                */
/* ------------------------------------------------------------------------- */

static char **m_rt_args_argv = NULL;
static size_t m_rt_args_count = 0;

static void m_rt_args_reset(int argc, char **argv, int start) {
    if (start < 0) start = 0;
    if (start > argc) start = argc;
    m_rt_args_argv = argv + start;
    m_rt_args_count = (size_t)(argc - start);
}

static int64_t m_rt_args_len(void) {
    return (int64_t)m_rt_args_count;
}

static bool m_rt_args_is_empty(void) {
    return m_rt_args_count == 0;
}

static bool m_rt_args_first(MStr **out) {
    if (m_rt_args_count == 0) return false;
    *out = m_text(m_rt_args_argv[0]);
    return true;
}

static bool m_rt_args_get(int64_t index, MStr **out) {
    if (index < 0 || (uint64_t)index >= (uint64_t)m_rt_args_count) return false;
    *out = m_text(m_rt_args_argv[index]);
    return true;
}

static MStrList m_rt_args_all(void) {
    MStrList list;
    memset(&list, 0, sizeof(list));
    for (size_t i = 0; i < m_rt_args_count; i++) {
        m_text_list_push_native(&list, m_text(m_rt_args_argv[i]));
    }
    return list;
}

static bool m_rt_args_contains(MStr *needle) {
    for (size_t i = 0; i < m_rt_args_count; i++) {
        size_t len = strlen(m_rt_args_argv[i]);
        if (len == needle->len && (len == 0 || memcmp(m_rt_args_argv[i], needle->data, len) == 0)) {
            return true;
        }
    }
    return false;
}

/* ------------------------------------------------------------------------- */
/* Environment, system information and clocks                                */
/* ------------------------------------------------------------------------- */

#ifdef _WIN32
extern char **environ;
#endif

static bool m_rt_env_get(MStr *name, MStr **out) {
    const char *value = getenv(name->data);
    if (!value) return false;
    *out = m_text(value);
    return true;
}

static bool m_rt_env_contains(MStr *name) {
    return getenv(name->data) != NULL;
}

typedef struct MRtEnvEntry {
    MStr *key;
    MStr *value;
} MRtEnvEntry;

static MRtEnvEntry *m_rt_env_snapshot = NULL;
static size_t m_rt_env_snapshot_count = 0;

static int m_rt_env_cmp(const void *left, const void *right) {
    const MRtEnvEntry *a = (const MRtEnvEntry *)left;
    const MRtEnvEntry *b = (const MRtEnvEntry *)right;
    size_t shared = a->key->len < b->key->len ? a->key->len : b->key->len;
    int order = shared ? memcmp(a->key->data, b->key->data, shared) : 0;
    if (order != 0) return order;
    return a->key->len < b->key->len ? -1 : (a->key->len > b->key->len ? 1 : 0);
}

static void m_rt_env_refresh(void) {
    if (m_rt_env_snapshot) {
        for (size_t i = 0; i < m_rt_env_snapshot_count; i++) {
            free(m_rt_env_snapshot[i].key);
            free(m_rt_env_snapshot[i].value);
        }
        free(m_rt_env_snapshot);
        m_rt_env_snapshot = NULL;
        m_rt_env_snapshot_count = 0;
    }
    if (!environ) return;
    size_t count = 0;
    while (environ[count]) count++;
    if (count == 0) return;
    m_rt_env_snapshot = (MRtEnvEntry *)calloc(count, sizeof(MRtEnvEntry));
    if (!m_rt_env_snapshot) { fputs("morrow: out of memory\n", stderr); exit(1); }
    size_t used = 0;
    for (size_t i = 0; i < count; i++) {
        const char *entry = environ[i];
        const char *equals = strchr(entry, '=');
        if (!equals) continue;
        m_rt_env_snapshot[used].key = m_text_n(entry, (size_t)(equals - entry));
        m_rt_env_snapshot[used].value = m_text(equals + 1);
        used++;
    }
    m_rt_env_snapshot_count = used;
    if (used > 1) qsort(m_rt_env_snapshot, used, sizeof(MRtEnvEntry), m_rt_env_cmp);
}

static size_t m_rt_env_count(void) {
    m_rt_env_refresh();
    return m_rt_env_snapshot_count;
}

static MStr *m_rt_env_key_at(size_t index) {
    if (index >= m_rt_env_snapshot_count) return NULL;
    return m_rt_mstr_copy(m_rt_env_snapshot[index].key);
}

static MStr *m_rt_env_value_at(size_t index) {
    if (index >= m_rt_env_snapshot_count) return NULL;
    return m_rt_mstr_copy(m_rt_env_snapshot[index].value);
}

static MStrList m_rt_env_keys(void) {
    m_rt_env_refresh();
    MStrList list;
    memset(&list, 0, sizeof(list));
    for (size_t i = 0; i < m_rt_env_snapshot_count; i++) {
        m_text_list_push_native(&list, m_rt_mstr_copy(m_rt_env_snapshot[i].key));
    }
    return list;
}

static bool m_rt_env_set(MStr *name, MStr *value) {
#ifdef _WIN32
    return _putenv_s(name->data, value->data) == 0;
#else
    return setenv(name->data, value->data, 1) == 0;
#endif
}

static bool m_rt_env_remove(MStr *name) {
#ifdef _WIN32
    return _putenv_s(name->data, "") == 0;
#else
    return unsetenv(name->data) == 0;
#endif
}

static MStr *m_rt_sys_os_name(void) {
#if defined(_WIN32)
    return m_text("windows");
#elif defined(__APPLE__)
    return m_text("macos");
#elif defined(__linux__)
    return m_text("linux");
#elif defined(__FreeBSD__)
    return m_text("freebsd");
#else
    return m_text("unknown");
#endif
}

static MStr *m_rt_sys_arch(void) {
#if defined(__x86_64__) || defined(_M_X64)
    return m_text("x86_64");
#elif defined(__aarch64__) || defined(_M_ARM64)
    return m_text("aarch64");
#elif defined(__i386__) || defined(_M_IX86)
    return m_text("x86");
#elif defined(__arm__) || defined(_M_ARM)
    return m_text("arm");
#elif defined(__riscv) && (__riscv_xlen == 64)
    return m_text("riscv64");
#else
    return m_text("unknown");
#endif
}

static MStr *m_rt_sys_family(void) {
#ifdef _WIN32
    return m_text("windows");
#else
    return m_text("unix");
#endif
}

static MStr *m_rt_sys_path_separator(void) {
    return m_rt_path_separator();
}

static MStr *m_rt_sys_line_separator(void) {
#ifdef _WIN32
    return m_text("\r\n");
#else
    return m_text("\n");
#endif
}

static MStr *m_rt_sys_temp_dir(void) {
#ifdef _WIN32
    char buffer[MAX_PATH + 1];
    DWORD length = GetTempPathA(MAX_PATH, buffer);
    if (length > 0 && length <= MAX_PATH) return m_text_n(buffer, length);
    return m_text(".");
#else
    const char *tmp = getenv("TMPDIR");
    if (tmp && *tmp) return m_text(tmp);
    return m_text("/tmp");
#endif
}

static bool m_rt_sys_home_dir(MStr **out) {
    const char *home = getenv("HOME");
#ifdef _WIN32
    if (!home || !*home) home = getenv("USERPROFILE");
#endif
    if (!home || !*home) return false;
    *out = m_text(home);
    return true;
}

static bool m_rt_sys_env_get(MStr *name, MStr **out) {
    return m_rt_env_get(name, out);
}

static int64_t m_rt_sys_process_id(void) {
#ifdef _WIN32
    return (int64_t)_getpid();
#else
    return (int64_t)getpid();
#endif
}

static int64_t m_rt_sys_cpu_count(void) {
#ifdef _WIN32
    SYSTEM_INFO info;
    GetSystemInfo(&info);
    return info.dwNumberOfProcessors > 0 ? (int64_t)info.dwNumberOfProcessors : 1;
#else
    long count = sysconf(_SC_NPROCESSORS_ONLN);
    return count > 0 ? (int64_t)count : 1;
#endif
}

static bool m_rt_sys_current_dir(MStr **out, MRtIoError *error) {
    m_rt_io_clear(error);
#ifdef _WIN32
    char buffer[MAX_PATH + 1];
    if (!_getcwd(buffer, MAX_PATH)) {
        m_rt_io_set_errno(error, errno);
        return false;
    }
    *out = m_text(buffer);
    return true;
#else
    size_t cap = 256;
    char *buffer = NULL;
    for (;;) {
        buffer = (char *)realloc(buffer, cap);
        if (!buffer) { fputs("morrow: out of memory\n", stderr); exit(1); }
        if (getcwd(buffer, cap)) {
            *out = m_text(buffer);
            free(buffer);
            return true;
        }
        if (errno != ERANGE) {
            int code = errno;
            free(buffer);
            m_rt_io_set_errno(error, code);
            return false;
        }
        cap *= 2;
    }
#endif
}

static bool m_rt_sys_set_current_dir(MStr *path, MRtIoError *error) {
    m_rt_io_clear(error);
#ifdef _WIN32
    if (_chdir(path->data) != 0) {
#else
    if (chdir(path->data) != 0) {
#endif
        m_rt_io_set_errno(error, errno);
        return false;
    }
    return true;
}

static bool m_rt_sys_executable_path(MStr **out) {
#ifdef _WIN32
    char buffer[MAX_PATH + 1];
    DWORD length = GetModuleFileNameA(NULL, buffer, MAX_PATH);
    if (length == 0) return false;
    *out = m_text_n(buffer, length);
    return true;
#elif defined(__linux__)
    size_t cap = 256;
    char *buffer = NULL;
    for (;;) {
        buffer = (char *)realloc(buffer, cap);
        if (!buffer) { fputs("morrow: out of memory\n", stderr); exit(1); }
        ssize_t length = readlink("/proc/self/exe", buffer, cap);
        if (length < 0) {
            free(buffer);
            return false;
        }
        if ((size_t)length < cap) {
            *out = m_text_n(buffer, (size_t)length);
            free(buffer);
            return true;
        }
        cap *= 2;
    }
#else
    (void)out;
    return false;
#endif
}

static int64_t m_rt_clock_now_millis(void) {
    struct timespec ts;
    if (timespec_get(&ts, TIME_UTC) == 0) {
        return (int64_t)time(NULL) * INT64_C(1000);
    }
    return (int64_t)ts.tv_sec * INT64_C(1000) + (int64_t)(ts.tv_nsec / 1000000L);
}

static int64_t m_rt_clock_monotonic_millis(void) {
#ifdef _WIN32
    return (int64_t)GetTickCount64();
#elif defined(MR_RT_CLOCK_MONOTONIC_ID)
    struct timespec ts;
    if (clock_gettime(MR_RT_CLOCK_MONOTONIC_ID, &ts) == 0) {
        return (int64_t)ts.tv_sec * INT64_C(1000) + (int64_t)(ts.tv_nsec / 1000000L);
    }
    return m_rt_clock_now_millis();
#else
    return m_rt_clock_now_millis();
#endif
}

static void m_rt_clock_sleep(int64_t millis) {
    if (millis <= 0) return;
#ifdef _WIN32
    Sleep((DWORD)millis);
#else
    struct timespec request;
    request.tv_sec = (time_t)(millis / 1000);
    request.tv_nsec = (long)((millis % 1000) * 1000000L);
    while (nanosleep(&request, &request) != 0 && errno == EINTR) {
    }
#endif
}

static bool m_rt_io_temp_file(MStr *prefix, MStr **out, MRtIoError *error) {
    static uint64_t counter = 0;
    m_rt_io_clear(error);
    MStr *dir = m_rt_sys_temp_dir();
    MBuf name = {0};
    if (prefix && prefix->len) m_buf_push(&name, prefix->data, prefix->len);
    char suffix[96];
    int length = snprintf(suffix, sizeof(suffix), "%" PRId64 "-%llu",
                          m_rt_sys_process_id(), (unsigned long long)(counter++));
    if (length > 0) m_buf_push(&name, suffix, (size_t)length);
    m_buf_push(&name, "\0", 1);
    MStr *name_text = m_text_n(name.data, name.len - 1);
    free(name.data);
    MStr *path = m_rt_path_join(dir, name_text);
    FILE *file = fopen(path->data, "wb");
    if (!file) {
        m_rt_io_set_errno(error, errno);
        return false;
    }
    fclose(file);
    *out = path;
    return true;
}

static bool m_rt_io_temp_dir(MStr *prefix, MStr **out, MRtIoError *error) {
    static uint64_t counter = 0;
    m_rt_io_clear(error);
    MStr *dir = m_rt_sys_temp_dir();
    MBuf name = {0};
    if (prefix && prefix->len) m_buf_push(&name, prefix->data, prefix->len);
    char suffix[96];
    int length = snprintf(suffix, sizeof(suffix), "%" PRId64 "-%llu",
                          m_rt_sys_process_id(), (unsigned long long)(counter++));
    if (length > 0) m_buf_push(&name, suffix, (size_t)length);
    MStr *name_text = m_text_n(name.data ? name.data : "", name.len);
    free(name.data);
    MStr *path = m_rt_path_join(dir, name_text);
    if (!m_rt_fs_create_dir_all(path, error)) return false;
    *out = path;
    return true;
}
