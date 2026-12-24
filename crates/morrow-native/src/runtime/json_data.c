/* Morrow native runtime: dynamic JSON values, CSV, TOML, XML and JSON Lines.
 * Included after core.c in the same translation unit. All helpers are static
 * and prefixed m_rt_ so they do not collide with generated code or sibling
 * runtime modules. Semantics mirror the interpreter (data_formats.rs and the
 * Json implementation in lib.rs).
 */
#include <ctype.h>
#include <errno.h>
#include <stdarg.h>

/* ------------------------------------------------------------------------ */
/* Shared UTF-8 and buffer helpers                                          */
/* ------------------------------------------------------------------------ */

static char m_rt_data_error[512];

static void m_rt_data_set_error(const char *format, ...) {
    va_list args;
    va_start(args, format);
    vsnprintf(m_rt_data_error, sizeof m_rt_data_error, format, args);
    va_end(args);
}

static const char *m_rt_json_last_error(void) {
    return m_rt_data_error;
}

static void *m_rt_data_alloc(size_t size) {
    void *pointer = malloc(size ? size : 1);
    if (!pointer) {
        fputs("morrow: out of memory\n", stderr);
        exit(1);
    }
    return pointer;
}

static void *m_rt_data_realloc(void *pointer, size_t size) {
    void *result = realloc(pointer, size ? size : 1);
    if (!result) {
        fputs("morrow: out of memory\n", stderr);
        exit(1);
    }
    return result;
}

/* Decode one UTF-8 scalar at byte `index`. Returns the byte count, or 0 for an
 * invalid sequence. */
static size_t m_rt_data_utf8_next(const char *data, size_t len, size_t index, uint32_t *out) {
    if (index >= len) return 0;
    unsigned char first = (unsigned char)data[index];
    if (first < 0x80) {
        *out = first;
        return 1;
    }
    size_t count;
    uint32_t value;
    if ((first & 0xE0) == 0xC0) {
        count = 2;
        value = first & 0x1F;
    } else if ((first & 0xF0) == 0xE0) {
        count = 3;
        value = first & 0x0F;
    } else if ((first & 0xF8) == 0xF0) {
        count = 4;
        value = first & 0x07;
    } else {
        return 0;
    }
    if (index + count > len) return 0;
    for (size_t i = 1; i < count; i++) {
        unsigned char next = (unsigned char)data[index + i];
        if ((next & 0xC0) != 0x80) return 0;
        value = (value << 6) | (next & 0x3F);
    }
    if ((count == 2 && value < 0x80) || (count == 3 && value < 0x800) ||
        (count == 4 && value < 0x10000) || value > 0x10FFFF ||
        (value >= 0xD800 && value <= 0xDFFF)) {
        return 0;
    }
    *out = value;
    return count;
}

static size_t m_rt_data_utf8_lenient(const char *data, size_t len, size_t index, uint32_t *out) {
    size_t consumed = m_rt_data_utf8_next(data, len, index, out);
    if (consumed == 0) {
        *out = 0xFFFD;
        return 1;
    }
    return consumed;
}

static size_t m_rt_data_utf8_encode(uint32_t cp, char out[4]) {
    if (cp < 0x80) {
        out[0] = (char)cp;
        return 1;
    }
    if (cp < 0x800) {
        out[0] = (char)(0xC0 | (cp >> 6));
        out[1] = (char)(0x80 | (cp & 0x3F));
        return 2;
    }
    if (cp < 0x10000) {
        out[0] = (char)(0xE0 | (cp >> 12));
        out[1] = (char)(0x80 | ((cp >> 6) & 0x3F));
        out[2] = (char)(0x80 | (cp & 0x3F));
        return 3;
    }
    out[0] = (char)(0xF0 | (cp >> 18));
    out[1] = (char)(0x80 | ((cp >> 12) & 0x3F));
    out[2] = (char)(0x80 | ((cp >> 6) & 0x3F));
    out[3] = (char)(0x80 | (cp & 0x3F));
    return 4;
}

static void m_rt_data_buf_push_cstr(MBuf *buffer, const char *text) {
    m_buf_push(buffer, text, strlen(text));
}

static void m_rt_data_buf_push_char(MBuf *buffer, char value) {
    m_buf_push(buffer, &value, 1);
}

static void m_rt_data_buf_push_cp(MBuf *buffer, uint32_t cp) {
    char encoded[4];
    size_t count = m_rt_data_utf8_encode(cp, encoded);
    m_buf_push(buffer, encoded, count);
}

static int64_t m_rt_data_utf8_char_len(MStr *text) {
    int64_t count = 0;
    for (size_t i = 0; i < text->len;) {
        uint32_t cp;
        i += m_rt_data_utf8_lenient(text->data, text->len, i, &cp);
        count++;
    }
    return count;
}

/* ------------------------------------------------------------------------ */
/* Dynamic JSON value                                                       */
/* ------------------------------------------------------------------------ */

typedef enum MJsonKind {
    M_JSON_NULL,
    M_JSON_BOOL,
    M_JSON_NUMBER,
    M_JSON_TEXT,
    M_JSON_ARRAY,
    M_JSON_OBJECT
} MJsonKind;

typedef struct MJson MJson;

typedef struct MJsonList {
    size_t len;
    MJson **items;
} MJsonList;

typedef struct MJsonObject {
    size_t len;
    MStr **keys;
    MJson **values;
} MJsonObject;

struct MJson {
    MJsonKind kind;
    bool boolean;
    /* Number lexeme, kept verbatim so stringify round-trips the source text. */
    MStr *number;
    MStr *text;
    MJsonList array;
    MJsonObject object;
};

static MJson *m_rt_json_alloc(MJsonKind kind) {
    MJson *value = (MJson *)m_rt_data_alloc(sizeof(MJson));
    memset(value, 0, sizeof(MJson));
    value->kind = kind;
    return value;
}

static MJson *m_rt_json_null(void) {
    return m_rt_json_alloc(M_JSON_NULL);
}

static MJson *m_rt_json_bool(bool value) {
    MJson *json = m_rt_json_alloc(M_JSON_BOOL);
    json->boolean = value;
    return json;
}

static MJson *m_rt_json_number_lexeme(const char *data, size_t len) {
    MJson *json = m_rt_json_alloc(M_JSON_NUMBER);
    json->number = m_text_n(data, len);
    return json;
}

static MJson *m_rt_json_int(int64_t value) {
    char buffer[32];
    snprintf(buffer, sizeof buffer, "%" PRId64, value);
    return m_rt_json_number_lexeme(buffer, strlen(buffer));
}

static MJson *m_rt_json_float(double value) {
    if (!isfinite(value)) {
        m_rt_data_set_error("a Float that is not finite cannot be encoded");
        return NULL;
    }
    if (value == trunc(value)) {
        char buffer[512];
        snprintf(buffer, sizeof buffer, "%.1f", value);
        return m_rt_json_number_lexeme(buffer, strlen(buffer));
    }
    MStr *text = m_text_of_float(value);
    return m_rt_json_number_lexeme(text->data, text->len);
}

static MJson *m_rt_json_text(MStr *text) {
    MJson *json = m_rt_json_alloc(M_JSON_TEXT);
    json->text = text;
    return json;
}

static MJson *m_rt_json_array(size_t len, MJson **items) {
    MJson *json = m_rt_json_alloc(M_JSON_ARRAY);
    json->array.len = len;
    if (len) {
        json->array.items = (MJson **)m_rt_data_alloc(len * sizeof(MJson *));
        memcpy(json->array.items, items, len * sizeof(MJson *));
    }
    return json;
}

static MJson *m_rt_json_from_list(MJsonList list) {
    return m_rt_json_array(list.len, list.items);
}

static MJson *m_rt_json_object(size_t len, MStr **keys, MJson **values) {
    MJson *json = m_rt_json_alloc(M_JSON_OBJECT);
    json->object.len = len;
    if (len) {
        json->object.keys = (MStr **)m_rt_data_alloc(len * sizeof(MStr *));
        json->object.values = (MJson **)m_rt_data_alloc(len * sizeof(MJson *));
        memcpy(json->object.keys, keys, len * sizeof(MStr *));
        memcpy(json->object.values, values, len * sizeof(MJson *));
    }
    return json;
}

static MJson *m_rt_json_get_key(MJson *json, MStr *key) {
    if (!json || json->kind != M_JSON_OBJECT) return NULL;
    for (size_t i = 0; i < json->object.len; i++) {
        if (m_text_eq(json->object.keys[i], key)) return json->object.values[i];
    }
    return NULL;
}

static MJson *m_rt_json_get_index(MJson *json, int64_t index) {
    if (!json || json->kind != M_JSON_ARRAY || index < 0) return NULL;
    if ((uint64_t)index >= (uint64_t)json->array.len) return NULL;
    return json->array.items[(size_t)index];
}

static bool m_rt_json_has(MJson *json, MStr *key) {
    return m_rt_json_get_key(json, key) != NULL;
}

static bool m_rt_json_is_null(MJson *json) {
    return json && json->kind == M_JSON_NULL;
}

static const char *m_rt_json_kind_name(MJson *json) {
    if (!json) return "null";
    switch (json->kind) {
        case M_JSON_NULL: return "null";
        case M_JSON_BOOL: return "a Boolean";
        case M_JSON_NUMBER: return "a number";
        case M_JSON_TEXT: return "Text";
        case M_JSON_ARRAY: return "an array";
        case M_JSON_OBJECT: return "an object";
    }
    return "null";
}

static bool m_rt_json_parse_i64_text(const char *data, size_t len, int64_t *out) {
    if (!data || len == 0) return false;
    size_t index = 0;
    if (data[0] == '-' || data[0] == '+') index = 1;
    if (index >= len) return false;
    for (size_t i = index; i < len; i++) {
        if (data[i] < '0' || data[i] > '9') return false;
    }
    char buffer[64];
    if (len >= sizeof buffer) return false;
    memcpy(buffer, data, len);
    buffer[len] = '\0';
    errno = 0;
    char *end = NULL;
    long long value = strtoll(buffer, &end, 10);
    if (errno == ERANGE || !end || *end != '\0') return false;
    *out = (int64_t)value;
    return true;
}

static bool m_rt_json_parse_f64_text(const char *data, size_t len, double *out) {
    if (!data || len == 0) return false;
    if (isspace((unsigned char)data[0])) return false;
    char buffer[512];
    if (len >= sizeof buffer) return false;
    memcpy(buffer, data, len);
    buffer[len] = '\0';
    char *end = NULL;
    double value = strtod(buffer, &end);
    if (!end || *end != '\0' || end == buffer) return false;
    *out = value;
    return true;
}

static bool m_rt_json_get_int_value(MJson *json, int64_t *out) {
    if (!json || json->kind != M_JSON_NUMBER) return false;
    if (m_rt_json_parse_i64_text(json->number->data, json->number->len, out)) return true;
    double value;
    if (!m_rt_json_parse_f64_text(json->number->data, json->number->len, &value)) return false;
    if (!isfinite(value) || value != trunc(value)) return false;
    double low = (double)INT64_MIN;
    double high = (double)INT64_MAX;
    if (value < low || value > high) return false;
    if (value >= high) {
        *out = INT64_MAX;
    } else if (value <= low) {
        *out = INT64_MIN;
    } else {
        *out = (int64_t)value;
    }
    return true;
}

static bool m_rt_json_get_float_value(MJson *json, double *out) {
    if (!json || json->kind != M_JSON_NUMBER) return false;
    double value;
    if (!m_rt_json_parse_f64_text(json->number->data, json->number->len, &value)) return false;
    if (!isfinite(value)) return false;
    *out = value;
    return true;
}

static bool m_rt_json_get_text_value(MJson *json, MStr **out) {
    if (!json || json->kind != M_JSON_TEXT) return false;
    *out = json->text;
    return true;
}

static bool m_rt_json_get_bool_value(MJson *json, bool *out) {
    if (!json || json->kind != M_JSON_BOOL) return false;
    *out = json->boolean;
    return true;
}

static MJsonList *m_rt_json_get_array_value(MJson *json) {
    if (!json || json->kind != M_JSON_ARRAY) return NULL;
    return &json->array;
}

static MJsonObject *m_rt_json_get_object_value(MJson *json) {
    if (!json || json->kind != M_JSON_OBJECT) return NULL;
    return &json->object;
}

static bool m_rt_json_field_text(MJson *json, MStr *key, MStr **out) {
    return m_rt_json_get_text_value(m_rt_json_get_key(json, key), out);
}

static bool m_rt_json_field_int(MJson *json, MStr *key, int64_t *out) {
    return m_rt_json_get_int_value(m_rt_json_get_key(json, key), out);
}

static bool m_rt_json_field_float(MJson *json, MStr *key, double *out) {
    return m_rt_json_get_float_value(m_rt_json_get_key(json, key), out);
}

static bool m_rt_json_field_bool(MJson *json, MStr *key, bool *out) {
    return m_rt_json_get_bool_value(m_rt_json_get_key(json, key), out);
}

static MJsonList *m_rt_json_field_array(MJson *json, MStr *key) {
    return m_rt_json_get_array_value(m_rt_json_get_key(json, key));
}

static MJsonObject *m_rt_json_field_object(MJson *json, MStr *key) {
    return m_rt_json_get_object_value(m_rt_json_get_key(json, key));
}

static int64_t m_rt_json_len(MJson *json) {
    if (!json) return 0;
    switch (json->kind) {
        case M_JSON_ARRAY: return (int64_t)json->array.len;
        case M_JSON_OBJECT: return (int64_t)json->object.len;
        case M_JSON_TEXT: return m_rt_data_utf8_char_len(json->text);
        default: return 0;
    }
}

static MJson *m_rt_json_at(MJson *json, MStr *pointer) {
    if (!json || !pointer) return NULL;
    if (pointer->len == 0) return json;
    MJson *current = json;
    size_t index = 0;
    while (index < pointer->len && pointer->data[index] == '/') index++;
    while (true) {
        size_t start = index;
        while (index < pointer->len && pointer->data[index] != '/') index++;
        /* Decode `~1` to `/` and `~0` to `~` in that order. */
        MBuf token;
        memset(&token, 0, sizeof token);
        for (size_t i = start; i < index; i++) {
            if (pointer->data[i] == '~' && i + 1 < index) {
                if (pointer->data[i + 1] == '1') {
                    m_rt_data_buf_push_cstr(&token, "/");
                    i++;
                    continue;
                }
                if (pointer->data[i + 1] == '0') {
                    m_rt_data_buf_push_cstr(&token, "~");
                    i++;
                    continue;
                }
            }
            m_rt_data_buf_push_char(&token, pointer->data[i]);
        }
        const char *part = token.data ? token.data : "";
        size_t part_len = token.len;
        if (current->kind == M_JSON_OBJECT) {
            MJson *found = NULL;
            for (size_t j = 0; j < current->object.len; j++) {
                MStr *key = current->object.keys[j];
                if (key->len == part_len && (part_len == 0 || memcmp(key->data, part, part_len) == 0)) {
                    found = current->object.values[j];
                    break;
                }
            }
            free(token.data);
            if (!found) return NULL;
            current = found;
        } else if (current->kind == M_JSON_ARRAY) {
            bool valid = part_len > 0;
            uint64_t number = 0;
            for (size_t j = 0; j < part_len && valid; j++) {
                if (part[j] < '0' || part[j] > '9') {
                    valid = false;
                    break;
                }
                uint64_t next = number * 10 + (uint64_t)(part[j] - '0');
                if (next / 10 != number) {
                    valid = false;
                    break;
                }
                number = next;
            }
            free(token.data);
            if (!valid || number >= (uint64_t)current->array.len) return NULL;
            current = current->array.items[(size_t)number];
        } else {
            free(token.data);
            return NULL;
        }
        if (index >= pointer->len) break;
        while (index < pointer->len && pointer->data[index] == '/') index++;
        if (index >= pointer->len) {
            /* A trailing slash names an empty key. */
            if (current->kind == M_JSON_OBJECT) {
                for (size_t j = 0; j < current->object.len; j++) {
                    if (current->object.keys[j]->len == 0) return current->object.values[j];
                }
            }
            return NULL;
        }
    }
    return current;
}

static bool m_rt_json_deep_equals(MJson *left, MJson *right) {
    if (!left || !right) return left == right;
    if (left->kind != right->kind) return false;
    switch (left->kind) {
        case M_JSON_NULL: return true;
        case M_JSON_BOOL: return left->boolean == right->boolean;
        case M_JSON_NUMBER: return m_text_eq(left->number, right->number);
        case M_JSON_TEXT: return m_text_eq(left->text, right->text);
        case M_JSON_ARRAY:
            if (left->array.len != right->array.len) return false;
            for (size_t i = 0; i < left->array.len; i++) {
                if (!m_rt_json_deep_equals(left->array.items[i], right->array.items[i])) return false;
            }
            return true;
        case M_JSON_OBJECT:
            if (left->object.len != right->object.len) return false;
            for (size_t i = 0; i < left->object.len; i++) {
                MJson *other = m_rt_json_get_key(right, left->object.keys[i]);
                if (!other || !m_rt_json_deep_equals(left->object.values[i], other)) return false;
            }
            return true;
    }
    return false;
}

/* The interpreter's generic equality currently returns false for Json values;
 * keep that observable behaviour under this name, and expose the structural
 * comparison separately as `m_rt_json_deep_equals`. */
static bool m_rt_json_equals(MJson *left, MJson *right) {
    (void)left;
    (void)right;
    return false;
}

/* ------------------------------------------------------------------------ */
/* JSON stringify                                                           */
/* ------------------------------------------------------------------------ */

static void m_rt_json_quote(MBuf *out, MStr *text) {
    m_rt_data_buf_push_cstr(out, "\"");
    for (size_t i = 0; i < text->len;) {
        uint32_t cp;
        size_t consumed = m_rt_data_utf8_next(text->data, text->len, i, &cp);
        if (consumed == 0) {
            m_rt_data_buf_push_cstr(out, "\\ufffd");
            i++;
            continue;
        }
        switch (cp) {
            case '"': m_rt_data_buf_push_cstr(out, "\\\""); break;
            case '\\': m_rt_data_buf_push_cstr(out, "\\\\"); break;
            case '\n': m_rt_data_buf_push_cstr(out, "\\n"); break;
            case '\r': m_rt_data_buf_push_cstr(out, "\\r"); break;
            case '\t': m_rt_data_buf_push_cstr(out, "\\t"); break;
            default:
                if (cp < 0x20) {
                    char escaped[8];
                    snprintf(escaped, sizeof escaped, "\\u%04x", (unsigned)cp);
                    m_rt_data_buf_push_cstr(out, escaped);
                } else {
                    m_buf_push(out, text->data + i, consumed);
                }
                break;
        }
        i += consumed;
    }
    m_rt_data_buf_push_cstr(out, "\"");
}

static void m_rt_json_indent(MBuf *out, size_t depth) {
    for (size_t i = 0; i < depth; i++) m_rt_data_buf_push_cstr(out, "  ");
}

static void m_rt_json_write(MBuf *out, MJson *json, bool pretty, size_t depth) {
    if (!json) {
        m_rt_data_buf_push_cstr(out, "null");
        return;
    }
    switch (json->kind) {
        case M_JSON_NULL:
            m_rt_data_buf_push_cstr(out, "null");
            break;
        case M_JSON_BOOL:
            m_rt_data_buf_push_cstr(out, json->boolean ? "true" : "false");
            break;
        case M_JSON_NUMBER:
            m_buf_push(out, json->number->data, json->number->len);
            break;
        case M_JSON_TEXT:
            m_rt_json_quote(out, json->text);
            break;
        case M_JSON_ARRAY:
            if (json->array.len == 0) {
                m_rt_data_buf_push_cstr(out, "[]");
                break;
            }
            m_rt_data_buf_push_cstr(out, "[");
            if (pretty) m_rt_data_buf_push_cstr(out, "\n");
            for (size_t i = 0; i < json->array.len; i++) {
                if (i) {
                    m_rt_data_buf_push_cstr(out, ",");
                    if (pretty) m_rt_data_buf_push_cstr(out, "\n");
                }
                if (pretty) m_rt_json_indent(out, depth + 1);
                m_rt_json_write(out, json->array.items[i], pretty, depth + 1);
            }
            if (pretty) {
                m_rt_data_buf_push_cstr(out, "\n");
                m_rt_json_indent(out, depth);
            }
            m_rt_data_buf_push_cstr(out, "]");
            break;
        case M_JSON_OBJECT:
            if (json->object.len == 0) {
                m_rt_data_buf_push_cstr(out, "{}");
                break;
            }
            m_rt_data_buf_push_cstr(out, "{");
            if (pretty) m_rt_data_buf_push_cstr(out, "\n");
            for (size_t i = 0; i < json->object.len; i++) {
                if (i) {
                    m_rt_data_buf_push_cstr(out, ",");
                    if (pretty) m_rt_data_buf_push_cstr(out, "\n");
                }
                if (pretty) m_rt_json_indent(out, depth + 1);
                m_rt_json_quote(out, json->object.keys[i]);
                m_rt_data_buf_push_cstr(out, pretty ? ": " : ":");
                m_rt_json_write(out, json->object.values[i], pretty, depth + 1);
            }
            if (pretty) {
                m_rt_data_buf_push_cstr(out, "\n");
                m_rt_json_indent(out, depth);
            }
            m_rt_data_buf_push_cstr(out, "}");
            break;
    }
}

static MStr *m_rt_json_stringify_compact(MJson *json) {
    MBuf out;
    memset(&out, 0, sizeof out);
    m_rt_json_write(&out, json, false, 0);
    return m_buf_text(&out);
}

static MStr *m_rt_json_stringify(MJson *json) {
    return m_rt_json_stringify_compact(json);
}

static MStr *m_rt_json_stringify_pretty(MJson *json) {
    MBuf out;
    memset(&out, 0, sizeof out);
    m_rt_json_write(&out, json, true, 0);
    return m_buf_text(&out);
}

/* ------------------------------------------------------------------------ */
/* JSON parser                                                              */
/* ------------------------------------------------------------------------ */

typedef struct MJsonParser {
    const char *data;
    size_t len;
    size_t pos;
} MJsonParser;

static void m_rt_json_skip_ws(MJsonParser *parser) {
    while (parser->pos < parser->len) {
        unsigned char c = (unsigned char)parser->data[parser->pos];
        if (c == ' ' || c == '\t' || c == '\n' || c == '\r' || c == '\x0c') parser->pos++;
        else break;
    }
}

static bool m_rt_json_parse_value(MJsonParser *parser, MJson **out);

static bool m_rt_json_parse_word(MJsonParser *parser, const char *word, MJson *value, MJson **out) {
    size_t len = strlen(word);
    if (parser->pos + len <= parser->len &&
        memcmp(parser->data + parser->pos, word, len) == 0) {
        parser->pos += len;
        *out = value;
        return true;
    }
    m_rt_data_set_error("expected `%s` at byte %zu", word, parser->pos);
    return false;
}

static bool m_rt_json_parse_string(MJsonParser *parser, MStr **out) {
    parser->pos++; /* opening quote */
    MBuf buffer;
    memset(&buffer, 0, sizeof buffer);
    while (true) {
        if (parser->pos >= parser->len) {
            m_rt_data_set_error("unterminated string");
            free(buffer.data);
            return false;
        }
        unsigned char byte = (unsigned char)parser->data[parser->pos];
        if (byte == '"') {
            parser->pos++;
            *out = m_buf_text(&buffer);
            return true;
        }
        if (byte == '\\') {
            parser->pos++;
            if (parser->pos >= parser->len) {
                m_rt_data_set_error("unterminated escape");
                free(buffer.data);
                return false;
            }
            unsigned char escape = (unsigned char)parser->data[parser->pos];
            parser->pos++;
            switch (escape) {
                case '"': m_rt_data_buf_push_char(&buffer, '"'); break;
                case '\\': m_rt_data_buf_push_char(&buffer, '\\'); break;
                case '/': m_rt_data_buf_push_char(&buffer, '/'); break;
                case 'b': m_rt_data_buf_push_char(&buffer, '\b'); break;
                case 'f': m_rt_data_buf_push_char(&buffer, '\f'); break;
                case 'n': m_rt_data_buf_push_char(&buffer, '\n'); break;
                case 'r': m_rt_data_buf_push_char(&buffer, '\r'); break;
                case 't': m_rt_data_buf_push_char(&buffer, '\t'); break;
                case 'u': {
                    if (parser->pos + 4 > parser->len) {
                        m_rt_data_set_error("short unicode escape");
                        free(buffer.data);
                        return false;
                    }
                    uint32_t code = 0;
                    for (size_t i = 0; i < 4; i++) {
                        unsigned char digit = (unsigned char)parser->data[parser->pos + i];
                        uint32_t value;
                        if (digit >= '0' && digit <= '9') value = (uint32_t)(digit - '0');
                        else if (digit >= 'a' && digit <= 'f') value = (uint32_t)(digit - 'a' + 10);
                        else if (digit >= 'A' && digit <= 'F') value = (uint32_t)(digit - 'A' + 10);
                        else {
                            m_rt_data_set_error("bad unicode escape");
                            free(buffer.data);
                            return false;
                        }
                        code = (code << 4) | value;
                    }
                    parser->pos += 4;
                    /* Surrogates are not scalar values; the interpreter replaces
                     * each unpaired surrogate code unit with U+FFFD. */
                    if (code >= 0xD800 && code <= 0xDFFF) code = 0xFFFD;
                    m_rt_data_buf_push_cp(&buffer, code);
                    break;
                }
                default:
                    m_rt_data_set_error("unknown escape `%c", (char)escape);
                    free(buffer.data);
                    return false;
            }
            continue;
        }
        if (byte < 0x20) {
            m_rt_data_set_error("control character in a string at byte %zu", parser->pos);
            free(buffer.data);
            return false;
        }
        uint32_t cp;
        size_t consumed = m_rt_data_utf8_next(parser->data, parser->len, parser->pos, &cp);
        if (consumed == 0) {
            m_rt_data_set_error("invalid UTF-8 in a string");
            free(buffer.data);
            return false;
        }
        m_buf_push(&buffer, parser->data + parser->pos, consumed);
        parser->pos += consumed;
    }
}

static bool m_rt_json_parse_number(MJsonParser *parser, MJson **out) {
    size_t start = parser->pos;
    if (parser->pos < parser->len && parser->data[parser->pos] == '-') parser->pos++;
    if (parser->pos >= parser->len) {
        m_rt_data_set_error("expected a digit at byte %zu", parser->pos);
        return false;
    }
    char c = parser->data[parser->pos];
    if (c == '0') {
        parser->pos++;
    } else if (c >= '1' && c <= '9') {
        while (parser->pos < parser->len && parser->data[parser->pos] >= '0' &&
               parser->data[parser->pos] <= '9') {
            parser->pos++;
        }
    } else {
        m_rt_data_set_error("expected a digit at byte %zu", parser->pos);
        return false;
    }
    if (parser->pos < parser->len && parser->data[parser->pos] == '.') {
        parser->pos++;
        if (parser->pos >= parser->len || parser->data[parser->pos] < '0' ||
            parser->data[parser->pos] > '9') {
            m_rt_data_set_error("expected a digit after `.` at byte %zu", parser->pos);
            return false;
        }
        while (parser->pos < parser->len && parser->data[parser->pos] >= '0' &&
               parser->data[parser->pos] <= '9') {
            parser->pos++;
        }
    }
    if (parser->pos < parser->len &&
        (parser->data[parser->pos] == 'e' || parser->data[parser->pos] == 'E')) {
        parser->pos++;
        if (parser->pos < parser->len &&
            (parser->data[parser->pos] == '+' || parser->data[parser->pos] == '-')) {
            parser->pos++;
        }
        if (parser->pos >= parser->len || parser->data[parser->pos] < '0' ||
            parser->data[parser->pos] > '9') {
            m_rt_data_set_error("expected an exponent at byte %zu", parser->pos);
            return false;
        }
        while (parser->pos < parser->len && parser->data[parser->pos] >= '0' &&
               parser->data[parser->pos] <= '9') {
            parser->pos++;
        }
    }
    *out = m_rt_json_number_lexeme(parser->data + start, parser->pos - start);
    return true;
}

static bool m_rt_json_parse_array(MJsonParser *parser, MJson **out) {
    parser->pos++; /* [ */
    MJsonList list;
    list.len = 0;
    list.items = NULL;
    m_rt_json_skip_ws(parser);
    if (parser->pos < parser->len && parser->data[parser->pos] == ']') {
        parser->pos++;
        *out = m_rt_json_from_list(list);
        return true;
    }
    while (true) {
        MJson *item = NULL;
        if (!m_rt_json_parse_value(parser, &item)) {
            free(list.items);
            return false;
        }
        list.items = (MJson **)m_rt_data_realloc(list.items, (list.len + 1) * sizeof(MJson *));
        list.items[list.len++] = item;
        m_rt_json_skip_ws(parser);
        if (parser->pos < parser->len && parser->data[parser->pos] == ',') {
            parser->pos++;
            continue;
        }
        if (parser->pos < parser->len && parser->data[parser->pos] == ']') {
            parser->pos++;
            *out = m_rt_json_from_list(list);
            return true;
        }
        m_rt_data_set_error("expected `,` or `]` at byte %zu", parser->pos);
        free(list.items);
        return false;
    }
}

static bool m_rt_json_parse_object(MJsonParser *parser, MJson **out) {
    parser->pos++; /* { */
    MStr **keys = NULL;
    MJson **values = NULL;
    size_t len = 0;
    m_rt_json_skip_ws(parser);
    if (parser->pos < parser->len && parser->data[parser->pos] == '}') {
        parser->pos++;
        *out = m_rt_json_object(0, NULL, NULL);
        return true;
    }
    while (true) {
        m_rt_json_skip_ws(parser);
        if (parser->pos >= parser->len || parser->data[parser->pos] != '"') {
            m_rt_data_set_error("expected a key at byte %zu", parser->pos);
            goto fail;
        }
        MStr *key = NULL;
        if (!m_rt_json_parse_string(parser, &key)) goto fail;
        m_rt_json_skip_ws(parser);
        if (parser->pos >= parser->len || parser->data[parser->pos] != ':') {
            m_rt_data_set_error("expected `:` at byte %zu", parser->pos);
            goto fail;
        }
        parser->pos++;
        MJson *value = NULL;
        if (!m_rt_json_parse_value(parser, &value)) goto fail;
        for (size_t i = 0; i < len; i++) {
            if (m_text_eq(keys[i], key)) {
                m_rt_data_set_error("duplicate object key `%s` at byte %zu", key->data, parser->pos);
                goto fail;
            }
        }
        keys = (MStr **)m_rt_data_realloc(keys, (len + 1) * sizeof(MStr *));
        values = (MJson **)m_rt_data_realloc(values, (len + 1) * sizeof(MJson *));
        keys[len] = key;
        values[len] = value;
        len++;
        m_rt_json_skip_ws(parser);
        if (parser->pos < parser->len && parser->data[parser->pos] == ',') {
            parser->pos++;
            continue;
        }
        if (parser->pos < parser->len && parser->data[parser->pos] == '}') {
            parser->pos++;
            *out = m_rt_json_object(len, keys, values);
            return true;
        }
        m_rt_data_set_error("expected `,` or `}` at byte %zu", parser->pos);
        goto fail;
    }
fail:
    free(keys);
    free(values);
    return false;
}

static bool m_rt_json_parse_value(MJsonParser *parser, MJson **out) {
    m_rt_json_skip_ws(parser);
    if (parser->pos >= parser->len) {
        m_rt_data_set_error("unexpected end of input");
        return false;
    }
    char c = parser->data[parser->pos];
    switch (c) {
        case '{': return m_rt_json_parse_object(parser, out);
        case '[': return m_rt_json_parse_array(parser, out);
        case '"': {
            MStr *text = NULL;
            if (!m_rt_json_parse_string(parser, &text)) return false;
            *out = m_rt_json_text(text);
            return true;
        }
        case 't': return m_rt_json_parse_word(parser, "true", m_rt_json_bool(true), out);
        case 'f': return m_rt_json_parse_word(parser, "false", m_rt_json_bool(false), out);
        case 'n': return m_rt_json_parse_word(parser, "null", m_rt_json_null(), out);
        default:
            if (c == '-' || (c >= '0' && c <= '9')) return m_rt_json_parse_number(parser, out);
            m_rt_data_set_error("unexpected character at byte %zu", parser->pos);
            return false;
    }
}

static MJson *m_rt_json_parse(MStr *text, bool *ok) {
    MJsonParser parser;
    parser.data = text->data;
    parser.len = text->len;
    parser.pos = 0;
    MJson *value = NULL;
    if (!m_rt_json_parse_value(&parser, &value)) {
        if (ok) *ok = false;
        return NULL;
    }
    m_rt_json_skip_ws(&parser);
    if (parser.pos != parser.len) {
        m_rt_data_set_error("unexpected text at byte %zu", parser.pos);
        if (ok) *ok = false;
        return NULL;
    }
    if (ok) *ok = true;
    return value;
}

static bool m_rt_json_is_valid(MStr *text) {
    bool ok = false;
    m_rt_json_parse(text, &ok);
    return ok;
}

/* ------------------------------------------------------------------------ */
/* CSV                                                                      */
/* ------------------------------------------------------------------------ */

typedef struct MCsvRow {
    MStr **fields;
    size_t len;
} MCsvRow;

static void m_rt_csv_row_push(MCsvRow *row, MStr *field) {
    row->fields = (MStr **)m_rt_data_realloc(row->fields, (row->len + 1) * sizeof(MStr *));
    row->fields[row->len++] = field;
}

static bool m_rt_csv_parse_impl(MStr *text, uint32_t delimiter, MJson **out) {
    MJson **rows = NULL;
    size_t row_count = 0;
    MCsvRow row;
    memset(&row, 0, sizeof row);
    MBuf field;
    memset(&field, 0, sizeof field);
    size_t index = 0;
    size_t line = 1;
    size_t quote_line = 1;
    bool field_started = false;
    bool in_quotes = false;
    bool any_content = false;
    if (text->len == 0) {
        *out = m_rt_json_array(0, NULL);
        return true;
    }
    while (index < text->len) {
        uint32_t ch;
        size_t consumed = m_rt_data_utf8_lenient(text->data, text->len, index, &ch);
        uint32_t next = 0;
        size_t next_consumed = 0;
        if (index + consumed < text->len) {
            next_consumed = m_rt_data_utf8_lenient(text->data, text->len, index + consumed, &next);
        }
        if (in_quotes) {
            if (ch == '"') {
                if (next_consumed && next == '"') {
                    m_rt_data_buf_push_char(&field, '"');
                    index += consumed + next_consumed;
                    continue;
                }
                in_quotes = false;
                index += consumed;
                if (index < text->len) {
                    uint32_t after;
                    m_rt_data_utf8_lenient(text->data, text->len, index, &after);
                    bool valid = after == delimiter || after == '\n';
                    if (after == '\r') {
                        size_t after_consumed = m_rt_data_utf8_lenient(text->data, text->len, index, &after);
                        uint32_t following = 0;
                        if (index + after_consumed < text->len) {
                            m_rt_data_utf8_lenient(text->data, text->len, index + after_consumed, &following);
                            valid = following == '\n';
                        }
                    }
                    if (!valid) {
                        m_rt_data_set_error(
                            "unexpected character `%c` after closing quote on line %zu",
                            (char)after, line);
                        goto fail;
                    }
                }
                continue;
            }
            if (ch == '\r') {
                if (next_consumed && next == '\n') {
                    m_rt_data_buf_push_char(&field, '\r');
                    m_rt_data_buf_push_char(&field, '\n');
                    line++;
                    index += consumed + next_consumed;
                    continue;
                }
                m_rt_data_buf_push_char(&field, '\r');
                index += consumed;
                continue;
            }
            if (ch == '\n') line++;
            m_rt_data_buf_push_cp(&field, ch);
            index += consumed;
            continue;
        }
        if (ch == '"' && !field_started && field.len == 0) {
            in_quotes = true;
            quote_line = line;
            field_started = true;
            any_content = true;
            index += consumed;
        } else if (ch == '"') {
            m_rt_data_set_error("quote inside an unquoted field on line %zu", line);
            goto fail;
        } else if (ch == delimiter) {
            m_rt_csv_row_push(&row, m_buf_text(&field));
            memset(&field, 0, sizeof field);
            field_started = false;
            any_content = true;
            index += consumed;
        } else if (ch == '\r' && next_consumed && next == '\n') {
            m_rt_csv_row_push(&row, m_buf_text(&field));
            memset(&field, 0, sizeof field);
            MStr **texts = row.fields;
            size_t texts_len = row.len;
            MJson **cells = (MJson **)m_rt_data_alloc(texts_len * sizeof(MJson *));
            for (size_t i = 0; i < texts_len; i++) cells[i] = m_rt_json_text(texts[i]);
            rows = (MJson **)m_rt_data_realloc(rows, (row_count + 1) * sizeof(MJson *));
            rows[row_count++] = m_rt_json_array(texts_len, cells);
            free(cells);
            free(row.fields);
            memset(&row, 0, sizeof row);
            field_started = false;
            any_content = false;
            line++;
            index += consumed + next_consumed;
        } else if (ch == '\n') {
            m_rt_csv_row_push(&row, m_buf_text(&field));
            memset(&field, 0, sizeof field);
            MStr **texts = row.fields;
            size_t texts_len = row.len;
            MJson **cells = (MJson **)m_rt_data_alloc(texts_len * sizeof(MJson *));
            for (size_t i = 0; i < texts_len; i++) cells[i] = m_rt_json_text(texts[i]);
            rows = (MJson **)m_rt_data_realloc(rows, (row_count + 1) * sizeof(MJson *));
            rows[row_count++] = m_rt_json_array(texts_len, cells);
            free(cells);
            free(row.fields);
            memset(&row, 0, sizeof row);
            field_started = false;
            any_content = false;
            line++;
            index += consumed;
        } else {
            m_rt_data_buf_push_cp(&field, ch);
            field_started = true;
            any_content = true;
            index += consumed;
        }
    }
    if (in_quotes) {
        m_rt_data_set_error("unterminated quoted field starting on line %zu", quote_line);
        goto fail;
    }
    if (any_content || row.len > 0 || field.len > 0 || field_started) {
        m_rt_csv_row_push(&row, m_buf_text(&field));
        memset(&field, 0, sizeof field);
        MStr **texts = row.fields;
        size_t texts_len = row.len;
        MJson **cells = (MJson **)m_rt_data_alloc(texts_len * sizeof(MJson *));
        for (size_t i = 0; i < texts_len; i++) cells[i] = m_rt_json_text(texts[i]);
        rows = (MJson **)m_rt_data_realloc(rows, (row_count + 1) * sizeof(MJson *));
        rows[row_count++] = m_rt_json_array(texts_len, cells);
        free(cells);
        free(row.fields);
        memset(&row, 0, sizeof row);
    }
    *out = m_rt_json_array(row_count, rows);
    free(rows);
    return true;
fail:
    free(field.data);
    free(row.fields);
    free(rows);
    return false;
}

static MJsonList m_rt_parse_csv_rows(MStr *text, MStr *delimiter, bool *ok) {
    uint32_t delim = ',';
    if (delimiter) {
        if (m_rt_data_utf8_char_len(delimiter) != 1) {
            m_rt_data_set_error("delimiter must be exactly one character");
            if (ok) *ok = false;
            MJsonList empty = {0, NULL};
            return empty;
        }
        uint32_t cp;
        m_rt_data_utf8_lenient(delimiter->data, delimiter->len, 0, &cp);
        delim = cp;
    }
    MJson *rows = NULL;
    if (!m_rt_csv_parse_impl(text, delim, &rows)) {
        if (ok) *ok = false;
        MJsonList empty = {0, NULL};
        return empty;
    }
    if (ok) *ok = true;
    return rows->array;
}

static MJsonList m_rt_parse_csv(MStr *text, bool *ok) {
    return m_rt_parse_csv_rows(text, NULL, ok);
}

static MJsonList m_rt_parse_csv_with(MStr *text, MStr *delimiter, bool *ok) {
    return m_rt_parse_csv_rows(text, delimiter, ok);
}

static MStr *m_rt_csv_format_rows(size_t row_count, const MStrList *rows, uint32_t delimiter) {
    MBuf out;
    memset(&out, 0, sizeof out);
    for (size_t r = 0; r < row_count; r++) {
        if (r > 0) m_rt_data_buf_push_char(&out, '\n');
        const MStrList *row = &rows[r];
        for (size_t c = 0; c < row->len; c++) {
            if (c > 0) m_rt_data_buf_push_cp(&out, delimiter);
            MStr *field = row->items[c];
            bool needs_quotes = false;
            for (size_t i = 0; i < field->len;) {
                uint32_t cp;
                size_t consumed = m_rt_data_utf8_lenient(field->data, field->len, i, &cp);
                if (cp == delimiter || cp == '"' || cp == '\n' || cp == '\r') {
                    needs_quotes = true;
                    break;
                }
                i += consumed;
            }
            if (needs_quotes) {
                m_rt_data_buf_push_char(&out, '"');
                for (size_t i = 0; i < field->len; i++) {
                    if (field->data[i] == '"') m_rt_data_buf_push_char(&out, '"');
                    m_rt_data_buf_push_char(&out, field->data[i]);
                }
                m_rt_data_buf_push_char(&out, '"');
            } else {
                m_buf_push(&out, field->data, field->len);
            }
        }
    }
    return m_buf_text(&out);
}

static MStr *m_rt_format_csv_rows(size_t row_count, const MStrList *rows) {
    return m_rt_csv_format_rows(row_count, rows, ',');
}

static MStr *m_rt_format_csv_rows_with(size_t row_count, const MStrList *rows, MStr *delimiter) {
    if (!delimiter || m_rt_data_utf8_char_len(delimiter) != 1) {
        m_rt_data_set_error("std.data.formatCsvWith needs a one-character delimiter");
        return NULL;
    }
    uint32_t cp;
    m_rt_data_utf8_lenient(delimiter->data, delimiter->len, 0, &cp);
    return m_rt_csv_format_rows(row_count, rows, cp);
}

static MStr *m_rt_write_csv_row(MStrList items) {
    return m_rt_csv_format_rows(1, &items, ',');
}

static bool m_rt_json_rows_to_text(MJson *value, size_t *row_count, MStrList **rows) {
    MJsonList *outer = m_rt_json_get_array_value(value);
    if (!outer) {
        m_rt_data_set_error("std.data.formatCsv needs list rows");
        return false;
    }
    MStrList *result = (MStrList *)m_rt_data_alloc((outer->len ? outer->len : 1) * sizeof(MStrList));
    for (size_t r = 0; r < outer->len; r++) {
        MJsonList *row = m_rt_json_get_array_value(outer->items[r]);
        if (!row) {
            m_rt_data_set_error("std.data.formatCsv needs list rows");
            free(result);
            return false;
        }
        MStr **fields = (MStr **)m_rt_data_alloc((row->len ? row->len : 1) * sizeof(MStr *));
        for (size_t c = 0; c < row->len; c++) {
            MStr *text = NULL;
            if (!m_rt_json_get_text_value(row->items[c], &text)) {
                m_rt_data_set_error("std.data.formatCsv needs Text cells");
                free(fields);
                free(result);
                return false;
            }
            fields[c] = text;
        }
        result[r].len = row->len;
        result[r].items = fields;
        result[r].native = NULL;
    }
    *row_count = outer->len;
    *rows = result;
    return true;
}

static MStr *m_rt_format_csv_json(MJson *value, bool *ok) {
    size_t count = 0;
    MStrList *rows = NULL;
    if (!m_rt_json_rows_to_text(value, &count, &rows)) {
        if (ok) *ok = false;
        return NULL;
    }
    if (ok) *ok = true;
    return m_rt_format_csv_rows(count, rows);
}

static MStr *m_rt_format_csv_json_with(MJson *value, MStr *delimiter, bool *ok) {
    size_t count = 0;
    MStrList *rows = NULL;
    if (!m_rt_json_rows_to_text(value, &count, &rows)) {
        if (ok) *ok = false;
        return NULL;
    }
    MStr *text = m_rt_format_csv_rows_with(count, rows, delimiter);
    if (!text) {
        if (ok) *ok = false;
        return NULL;
    }
    if (ok) *ok = true;
    return text;
}

/* ------------------------------------------------------------------------ */
/* TOML                                                                     */
/* ------------------------------------------------------------------------ */

typedef enum MTomlKind { M_TOML_DATA, M_TOML_TABLE, M_TOML_ARRAY_TABLES } MTomlKind;

typedef struct MToml MToml;

struct MToml {
    MTomlKind kind;
    MJson *data;
    size_t len;
    MStr **keys;
    MToml **values;
};

static MToml *m_rt_toml_new(MTomlKind kind) {
    MToml *value = (MToml *)m_rt_data_alloc(sizeof(MToml));
    memset(value, 0, sizeof(MToml));
    value->kind = kind;
    return value;
}

static MToml *m_rt_toml_data(MJson *data) {
    MToml *value = m_rt_toml_new(M_TOML_DATA);
    value->data = data;
    return value;
}

static void m_rt_toml_push(MToml *table, MStr *key, MToml *value) {
    table->keys = (MStr **)m_rt_data_realloc(table->keys, (table->len + 1) * sizeof(MStr *));
    table->values = (MToml **)m_rt_data_realloc(table->values, (table->len + 1) * sizeof(MToml *));
    table->keys[table->len] = key;
    table->values[table->len] = value;
    table->len++;
}

static long m_rt_toml_find(MToml *table, MStr *key) {
    for (size_t i = 0; i < table->len; i++) {
        if (m_text_eq(table->keys[i], key)) return (long)i;
    }
    return -1;
}

static MJson *m_rt_toml_into_json(MToml *value) {
    switch (value->kind) {
        case M_TOML_DATA:
            return value->data;
        case M_TOML_TABLE: {
            MJson **items = (MJson **)m_rt_data_alloc((value->len ? value->len : 1) * sizeof(MJson *));
            for (size_t i = 0; i < value->len; i++) items[i] = m_rt_toml_into_json(value->values[i]);
            MJson *result = m_rt_json_object(value->len, value->keys, items);
            free(items);
            return result;
        }
        case M_TOML_ARRAY_TABLES: {
            MJson **items = (MJson **)m_rt_data_alloc((value->len ? value->len : 1) * sizeof(MJson *));
            for (size_t i = 0; i < value->len; i++) items[i] = m_rt_toml_into_json(value->values[i]);
            MJson *result = m_rt_json_array(value->len, items);
            free(items);
            return result;
        }
    }
    return m_rt_json_null();
}

typedef struct MTomlParser {
    uint32_t *chars;
    size_t len;
    size_t pos;
    size_t line;
} MTomlParser;

static void m_rt_toml_free_chars(MTomlParser *parser) {
    free(parser->chars);
    parser->chars = NULL;
}

static bool m_rt_toml_fail(MTomlParser *parser, const char *format, ...) {
    char message[256];
    va_list args;
    va_start(args, format);
    vsnprintf(message, sizeof message, format, args);
    va_end(args);
    m_rt_data_set_error("line %zu: %s", parser->line, message);
    return false;
}

static bool m_rt_toml_peek(MTomlParser *parser, uint32_t *out) {
    if (parser->pos >= parser->len) return false;
    *out = parser->chars[parser->pos];
    return true;
}

static uint32_t m_rt_toml_peek_at(MTomlParser *parser, size_t offset) {
    if (parser->pos + offset >= parser->len) return 0;
    return parser->chars[parser->pos + offset];
}

static uint32_t m_rt_toml_bump(MTomlParser *parser) {
    if (parser->pos >= parser->len) return 0;
    uint32_t ch = parser->chars[parser->pos++];
    if (ch == '\n') parser->line++;
    return ch;
}

static void m_rt_toml_skip_spaces(MTomlParser *parser) {
    while (parser->pos < parser->len &&
           (parser->chars[parser->pos] == ' ' || parser->chars[parser->pos] == '\t')) {
        parser->pos++;
    }
}

static void m_rt_toml_skip_comment(MTomlParser *parser) {
    if (parser->pos < parser->len && parser->chars[parser->pos] == '#') {
        while (parser->pos < parser->len && parser->chars[parser->pos] != '\n') parser->pos++;
    }
}

static void m_rt_toml_skip_blank(MTomlParser *parser) {
    while (true) {
        m_rt_toml_skip_spaces(parser);
        m_rt_toml_skip_comment(parser);
        if (parser->pos >= parser->len) break;
        uint32_t ch = parser->chars[parser->pos];
        if (ch == '\r' || ch == '\n') {
            if (ch == '\r' && m_rt_toml_peek_at(parser, 1) == '\n') parser->pos++;
            m_rt_toml_bump(parser);
        } else if (ch == '\t') {
            parser->pos++;
        } else {
            break;
        }
    }
}

static bool m_rt_toml_expect_end_of_line(MTomlParser *parser) {
    m_rt_toml_skip_spaces(parser);
    m_rt_toml_skip_comment(parser);
    if (parser->pos >= parser->len) return true;
    uint32_t ch = parser->chars[parser->pos];
    if (ch == '\n') {
        m_rt_toml_bump(parser);
        return true;
    }
    if (ch == '\r' && m_rt_toml_peek_at(parser, 1) == '\n') {
        parser->pos++;
        m_rt_toml_bump(parser);
        return true;
    }
    return m_rt_toml_fail(parser, "unexpected trailing character `%c`", (char)ch);
}

static bool m_rt_toml_parse_basic_string(MTomlParser *parser, MStr **out) {
    m_rt_toml_bump(parser);
    MBuf buffer;
    memset(&buffer, 0, sizeof buffer);
    while (true) {
        if (parser->pos >= parser->len) {
            free(buffer.data);
            return m_rt_toml_fail(parser, "unterminated basic string");
        }
        uint32_t ch = m_rt_toml_bump(parser);
        if (ch == '"') {
            *out = m_buf_text(&buffer);
            return true;
        }
        if (ch == '\n') {
            free(buffer.data);
            return m_rt_toml_fail(parser, "newline in basic string");
        }
        if (ch == '\\') {
            if (parser->pos >= parser->len) {
                free(buffer.data);
                return m_rt_toml_fail(parser, "unterminated escape");
            }
            uint32_t escape = m_rt_toml_bump(parser);
            switch (escape) {
                case '"': m_rt_data_buf_push_char(&buffer, '"'); break;
                case '\\': m_rt_data_buf_push_char(&buffer, '\\'); break;
                case 'b': m_rt_data_buf_push_char(&buffer, '\b'); break;
                case 't': m_rt_data_buf_push_char(&buffer, '\t'); break;
                case 'n': m_rt_data_buf_push_char(&buffer, '\n'); break;
                case 'f': m_rt_data_buf_push_char(&buffer, '\f'); break;
                case 'r': m_rt_data_buf_push_char(&buffer, '\r'); break;
                case 'u':
                case 'U': {
                    size_t digits = escape == 'u' ? 4 : 8;
                    uint32_t code = 0;
                    for (size_t i = 0; i < digits; i++) {
                        if (parser->pos >= parser->len) {
                            free(buffer.data);
                            return m_rt_toml_fail(parser, "short unicode escape");
                        }
                        uint32_t digit = m_rt_toml_bump(parser);
                        uint32_t value;
                        if (digit >= '0' && digit <= '9') value = digit - '0';
                        else if (digit >= 'a' && digit <= 'f') value = digit - 'a' + 10;
                        else if (digit >= 'A' && digit <= 'F') value = digit - 'A' + 10;
                        else {
                            free(buffer.data);
                            return m_rt_toml_fail(parser, "invalid unicode escape digit");
                        }
                        code = (code << 4) | value;
                    }
                    if (code > 0x10FFFF || (code >= 0xD800 && code <= 0xDFFF)) {
                        free(buffer.data);
                        return m_rt_toml_fail(parser, "unicode escape is not a scalar value");
                    }
                    m_rt_data_buf_push_cp(&buffer, code);
                    break;
                }
                default:
                    free(buffer.data);
                    return m_rt_toml_fail(parser, "unknown escape `\\%c`", (char)escape);
            }
            continue;
        }
        m_rt_data_buf_push_cp(&buffer, ch);
    }
}

static bool m_rt_toml_parse_literal_string(MTomlParser *parser, MStr **out) {
    m_rt_toml_bump(parser);
    MBuf buffer;
    memset(&buffer, 0, sizeof buffer);
    while (true) {
        if (parser->pos >= parser->len) {
            free(buffer.data);
            return m_rt_toml_fail(parser, "unterminated literal string");
        }
        uint32_t ch = m_rt_toml_bump(parser);
        if (ch == '\'') {
            *out = m_buf_text(&buffer);
            return true;
        }
        if (ch == '\n') {
            free(buffer.data);
            return m_rt_toml_fail(parser, "newline in literal string");
        }
        m_rt_data_buf_push_cp(&buffer, ch);
    }
}

static bool m_rt_toml_parse_key(MTomlParser *parser, MStr **out) {
    uint32_t ch;
    if (!m_rt_toml_peek(parser, &ch)) return m_rt_toml_fail(parser, "expected a key");
    if (ch == '"') return m_rt_toml_parse_basic_string(parser, out);
    if (ch == '\'') return m_rt_toml_parse_literal_string(parser, out);
    if ((ch >= '0' && ch <= '9') || (ch >= 'A' && ch <= 'Z') || (ch >= 'a' && ch <= 'z') ||
        ch == '_' || ch == '-') {
        MBuf buffer;
        memset(&buffer, 0, sizeof buffer);
        while (parser->pos < parser->len) {
            uint32_t c = parser->chars[parser->pos];
            if ((c >= '0' && c <= '9') || (c >= 'A' && c <= 'Z') || (c >= 'a' && c <= 'z') ||
                c == '_' || c == '-') {
                m_rt_data_buf_push_cp(&buffer, c);
                parser->pos++;
            } else {
                break;
            }
        }
        *out = m_buf_text(&buffer);
        return true;
    }
    return m_rt_toml_fail(parser, "invalid key character `%c`", (char)ch);
}

static bool m_rt_toml_parse_key_path(MTomlParser *parser, MStr ***keys, size_t *count) {
    *keys = NULL;
    *count = 0;
    while (true) {
        m_rt_toml_skip_spaces(parser);
        MStr *key = NULL;
        if (!m_rt_toml_parse_key(parser, &key)) {
            free(*keys);
            *keys = NULL;
            *count = 0;
            return false;
        }
        *keys = (MStr **)m_rt_data_realloc(*keys, (*count + 1) * sizeof(MStr *));
        (*keys)[(*count)++] = key;
        m_rt_toml_skip_spaces(parser);
        if (parser->pos < parser->len && parser->chars[parser->pos] == '.') {
            parser->pos++;
            continue;
        }
        break;
    }
    return true;
}

static bool m_rt_toml_parse_value(MTomlParser *parser, MToml **out);

static void m_rt_toml_skip_array_space(MTomlParser *parser) {
    while (true) {
        m_rt_toml_skip_spaces(parser);
        m_rt_toml_skip_comment(parser);
        if (parser->pos >= parser->len) break;
        uint32_t ch = parser->chars[parser->pos];
        if (ch == '\n') {
            m_rt_toml_bump(parser);
        } else if (ch == '\r' && m_rt_toml_peek_at(parser, 1) == '\n') {
            parser->pos++;
            m_rt_toml_bump(parser);
        } else {
            break;
        }
    }
}

static bool m_rt_toml_parse_array(MTomlParser *parser, MToml **out) {
    m_rt_toml_bump(parser);
    MJson **items = NULL;
    size_t len = 0;
    while (true) {
        m_rt_toml_skip_array_space(parser);
        uint32_t ch;
        if (m_rt_toml_peek(parser, &ch) && ch == ']') {
            parser->pos++;
            *out = m_rt_toml_data(m_rt_json_array(len, items));
            free(items);
            return true;
        }
        MToml *value = NULL;
        if (!m_rt_toml_parse_value(parser, &value)) {
            free(items);
            return false;
        }
        if (value->kind != M_TOML_DATA) {
            free(items);
            return m_rt_toml_fail(parser, "nested table in inline array");
        }
        items = (MJson **)m_rt_data_realloc(items, (len + 1) * sizeof(MJson *));
        items[len++] = value->data;
        m_rt_toml_skip_array_space(parser);
        if (parser->pos >= parser->len) {
            free(items);
            return m_rt_toml_fail(parser, "expected `,` or `]` in array");
        }
        uint32_t sep = m_rt_toml_bump(parser);
        if (sep == ',') {
            m_rt_toml_skip_array_space(parser);
            if (m_rt_toml_peek(parser, &ch) && ch == ']') {
                parser->pos++;
                *out = m_rt_toml_data(m_rt_json_array(len, items));
                free(items);
                return true;
            }
            continue;
        }
        if (sep == ']') {
            *out = m_rt_toml_data(m_rt_json_array(len, items));
            free(items);
            return true;
        }
        free(items);
        return m_rt_toml_fail(parser, "expected `,` or `]` in array");
    }
}

static bool m_rt_toml_insert_path(MTomlParser *parser, MToml *root, MStr **path, size_t count,
                                  MToml *value) {
    if (root->kind != M_TOML_TABLE) return m_rt_toml_fail(parser, "document root must be a table");
    if (count == 0) return m_rt_toml_fail(parser, "empty key");
    MToml *table = root;
    for (size_t i = 0; i + 1 < count; i++) {
        long index = m_rt_toml_find(table, path[i]);
        if (index < 0) {
            MToml *child = m_rt_toml_new(M_TOML_TABLE);
            m_rt_toml_push(table, path[i], child);
            table = child;
        } else {
            MToml *entry = table->values[index];
            if (entry->kind == M_TOML_TABLE) {
                table = entry;
            } else if (entry->kind == M_TOML_ARRAY_TABLES && entry->len > 0 &&
                       entry->values[entry->len - 1]->kind == M_TOML_TABLE) {
                table = entry->values[entry->len - 1];
            } else {
                return m_rt_toml_fail(parser, "`%s` is not a table", path[i]->data);
            }
        }
    }
    MStr *last = path[count - 1];
    if (m_rt_toml_find(table, last) >= 0) {
        return m_rt_toml_fail(parser, "duplicate key `%s`", last->data);
    }
    m_rt_toml_push(table, last, value);
    return true;
}

static bool m_rt_toml_parse_inline_table(MTomlParser *parser, MToml **out) {
    m_rt_toml_bump(parser);
    MToml *table = m_rt_toml_new(M_TOML_TABLE);
    while (true) {
        m_rt_toml_skip_spaces(parser);
        uint32_t ch;
        if (m_rt_toml_peek(parser, &ch) && ch == '}') {
            parser->pos++;
            *out = table;
            return true;
        }
        MStr **path = NULL;
        size_t count = 0;
        if (!m_rt_toml_parse_key_path(parser, &path, &count)) return false;
        m_rt_toml_skip_spaces(parser);
        if (parser->pos >= parser->len || m_rt_toml_bump(parser) != '=') {
            free(path);
            return m_rt_toml_fail(parser, "expected `=` in inline table");
        }
        m_rt_toml_skip_spaces(parser);
        MToml *value = NULL;
        if (!m_rt_toml_parse_value(parser, &value)) {
            free(path);
            return false;
        }
        if (!m_rt_toml_insert_path(parser, table, path, count, value)) {
            free(path);
            return false;
        }
        free(path);
        m_rt_toml_skip_spaces(parser);
        if (parser->pos >= parser->len) {
            return m_rt_toml_fail(parser, "expected `,` or `}` in inline table");
        }
        uint32_t sep = m_rt_toml_bump(parser);
        if (sep == ',') continue;
        if (sep == '}') {
            *out = table;
            return true;
        }
        return m_rt_toml_fail(parser, "expected `,` or `}` in inline table");
    }
}

static bool m_rt_toml_parse_integer(const uint32_t *chars, size_t len, const char *sign,
                                    int radix, MStr **out) {
    if (len == 0) return false;
    if (chars[0] == '_' || chars[len - 1] == '_') return false;
    for (size_t i = 0; i + 1 < len; i++) {
        if (chars[i] == '_' && chars[i + 1] == '_') return false;
    }
    bool has_underscore = false;
    for (size_t i = 0; i < len; i++) {
        if (chars[i] == '_') has_underscore = true;
    }
    if (has_underscore && radix != 10) return false;
    char digits[80];
    size_t count = 0;
    for (size_t i = 0; i < len; i++) {
        uint32_t ch = chars[i];
        if (ch == '_') continue;
        if (count + 1 >= sizeof digits) return false;
        bool valid = false;
        if (ch >= '0' && ch <= '9') valid = (int)(ch - '0') < radix;
        else if (ch >= 'a' && ch <= 'z') valid = (int)(ch - 'a' + 10) < radix;
        else if (ch >= 'A' && ch <= 'Z') valid = (int)(ch - 'A' + 10) < radix;
        if (!valid) return false;
        digits[count++] = (char)ch;
    }
    if (count == 0) return false;
    digits[count] = '\0';
    if (radix == 10 && sign[0] == '\0' && count > 1 && digits[0] == '0') return false;
    errno = 0;
    char *end = NULL;
    long long value = strtoll(digits, &end, radix);
    if (errno == ERANGE || !end || *end != '\0') return false;
    char buffer[40];
    if (sign[0] == '-') snprintf(buffer, sizeof buffer, "-%lld", value);
    else snprintf(buffer, sizeof buffer, "%lld", value);
    *out = m_text(buffer);
    return true;
}

static bool m_rt_toml_is_float(const uint32_t *chars, size_t len) {
    size_t start = 0;
    if (len > 0 && (chars[0] == '-' || chars[0] == '+')) start = 1;
    if (start >= len) return false;
    bool has_marker = false;
    for (size_t i = start; i + 1 < len; i++) {
        if (chars[i] == '_' && chars[i + 1] == '_') return false;
    }
    if (chars[start] == '_' || chars[len - 1] == '_') return false;
    char buffer[128];
    size_t count = 0;
    for (size_t i = start; i < len; i++) {
        uint32_t ch = chars[i];
        if (ch == '.' || ch == 'e' || ch == 'E') has_marker = true;
        bool allowed = (ch >= '0' && ch <= '9') || ch == '.' || ch == 'e' || ch == 'E' ||
                       ch == '+' || ch == '-';
        if (!allowed || count + 1 >= sizeof buffer) return false;
        buffer[count++] = (char)ch;
    }
    if (!has_marker) return false;
    buffer[count] = '\0';
    char *end = NULL;
    errno = 0;
    (void)strtod(buffer, &end);
    return end && *end == '\0' && end != buffer;
}

static bool m_rt_toml_parse_scalar(MTomlParser *parser, MToml **out) {
    uint32_t *token = NULL;
    size_t len = 0;
    while (parser->pos < parser->len) {
        uint32_t ch = parser->chars[parser->pos];
        bool stop = ch == ',' || ch == ']' || ch == '}' || ch == '#' || ch == ' ' || ch == '\t' ||
                    ch == '\n' || ch == '\r';
        if (stop) break;
        token = (uint32_t *)m_rt_data_realloc(token, (len + 1) * sizeof(uint32_t));
        token[len++] = ch;
        parser->pos++;
    }
    if (len == 0) {
        free(token);
        return m_rt_toml_fail(parser, "expected a value");
    }
    if (len == 4 && token[0] == 't' && token[1] == 'r' && token[2] == 'u' && token[3] == 'e') {
        free(token);
        *out = m_rt_toml_data(m_rt_json_bool(true));
        return true;
    }
    if (len == 5 && token[0] == 'f' && token[1] == 'a' && token[2] == 'l' && token[3] == 's' &&
        token[4] == 'e') {
        free(token);
        *out = m_rt_toml_data(m_rt_json_bool(false));
        return true;
    }
    /* Integer forms: optional sign then 0x/0o/0b/decimal. */
    size_t rest_start = 0;
    const char *sign = "";
    if (token[0] == '-') {
        sign = "-";
        rest_start = 1;
    } else if (token[0] == '+') {
        rest_start = 1;
    }
    int radix = 10;
    size_t digits_start = rest_start;
    if (rest_start + 2 <= len && token[rest_start] == '0') {
        if (token[rest_start + 1] == 'x') {
            radix = 16;
            digits_start = rest_start + 2;
        } else if (token[rest_start + 1] == 'o') {
            radix = 8;
            digits_start = rest_start + 2;
        } else if (token[rest_start + 1] == 'b') {
            radix = 2;
            digits_start = rest_start + 2;
        }
    }
    MStr *number = NULL;
    if (m_rt_toml_parse_integer(token + digits_start, len - digits_start, sign, radix, &number)) {
        free(token);
        *out = m_rt_toml_data(m_rt_json_number_lexeme(number->data, number->len));
        return true;
    }
    if (m_rt_toml_is_float(token, len)) {
        MBuf buffer;
        memset(&buffer, 0, sizeof buffer);
        for (size_t i = 0; i < len; i++) m_rt_data_buf_push_cp(&buffer, token[i]);
        MStr *text = m_buf_text(&buffer);
        free(token);
        *out = m_rt_toml_data(m_rt_json_number_lexeme(text->data, text->len));
        return true;
    }
    bool datetime = false;
    for (size_t i = 0; i < len; i++) {
        if (token[i] == '-' || token[i] == ':') datetime = true;
    }
    if (datetime) {
        bool valid = true;
        for (size_t i = 0; i < len; i++) {
            uint32_t ch = token[i];
            bool ok = (ch >= '0' && ch <= '9') || (ch >= 'A' && ch <= 'Z') ||
                      (ch >= 'a' && ch <= 'z') || ch == '-' || ch == ':' || ch == '+' || ch == '.';
            if (!ok) valid = false;
        }
        if (valid) {
            MBuf buffer;
            memset(&buffer, 0, sizeof buffer);
            for (size_t i = 0; i < len; i++) m_rt_data_buf_push_cp(&buffer, token[i]);
            free(token);
            *out = m_rt_toml_data(m_rt_json_text(m_buf_text(&buffer)));
            return true;
        }
    }
    MBuf raw;
    memset(&raw, 0, sizeof raw);
    for (size_t i = 0; i < len; i++) m_rt_data_buf_push_cp(&raw, token[i]);
    MStr *display = m_buf_text(&raw);
    m_rt_toml_fail(parser, "invalid value `%s`", display->data);
    free(token);
    return false;
}

static bool m_rt_toml_parse_value(MTomlParser *parser, MToml **out) {
    m_rt_toml_skip_spaces(parser);
    uint32_t ch;
    if (!m_rt_toml_peek(parser, &ch)) return m_rt_toml_fail(parser, "expected a value");
    if (ch == '"' || ch == '\'') {
        MStr *text = NULL;
        bool ok = ch == '"' ? m_rt_toml_parse_basic_string(parser, &text)
                            : m_rt_toml_parse_literal_string(parser, &text);
        if (!ok) return false;
        *out = m_rt_toml_data(m_rt_json_text(text));
        return true;
    }
    if (ch == '[') return m_rt_toml_parse_array(parser, out);
    if (ch == '{') return m_rt_toml_parse_inline_table(parser, out);
    return m_rt_toml_parse_scalar(parser, out);
}

static bool m_rt_toml_ensure_table(MTomlParser *parser, MToml *root, MStr **path, size_t count,
                                   bool array_table) {
    if (root->kind != M_TOML_TABLE) return m_rt_toml_fail(parser, "document root must be a table");
    if (count == 0) return m_rt_toml_fail(parser, "empty table header");
    MToml *table = root;
    for (size_t i = 0; i + 1 < count; i++) {
        long index = m_rt_toml_find(table, path[i]);
        if (index < 0) {
            MToml *child = m_rt_toml_new(M_TOML_TABLE);
            m_rt_toml_push(table, path[i], child);
            table = child;
        } else {
            MToml *entry = table->values[index];
            if (entry->kind == M_TOML_TABLE) {
                table = entry;
            } else if (entry->kind == M_TOML_ARRAY_TABLES && entry->len > 0 &&
                       entry->values[entry->len - 1]->kind == M_TOML_TABLE) {
                table = entry->values[entry->len - 1];
            } else {
                return m_rt_toml_fail(parser, "`%s` is not a table", path[i]->data);
            }
        }
    }
    MStr *last = path[count - 1];
    long index = m_rt_toml_find(table, last);
    if (array_table) {
        if (index < 0) {
            MToml *arrays = m_rt_toml_new(M_TOML_ARRAY_TABLES);
            m_rt_toml_push(table, last, arrays);
            index = (long)(table->len - 1);
        }
        MToml *entry = table->values[index];
        if (entry->kind != M_TOML_ARRAY_TABLES) {
            return m_rt_toml_fail(parser, "`%s` was already defined as a non-array table", last->data);
        }
        entry->values = (MToml **)m_rt_data_realloc(entry->values, (entry->len + 1) * sizeof(MToml *));
        entry->values[entry->len++] = m_rt_toml_new(M_TOML_TABLE);
        return true;
    }
    if (index < 0) {
        m_rt_toml_push(table, last, m_rt_toml_new(M_TOML_TABLE));
        return true;
    }
    MToml *entry = table->values[index];
    if (entry->kind == M_TOML_TABLE) return true;
    if (entry->kind == M_TOML_ARRAY_TABLES) {
        return m_rt_toml_fail(parser, "`%s` is an array of tables; use `[[%s]]`", last->data,
                              last->data);
    }
    return m_rt_toml_fail(parser, "`%s` is already defined", last->data);
}

static MJson *m_rt_json_parse_toml(MStr *text, bool *ok) {
    MTomlParser parser;
    parser.chars = (uint32_t *)m_rt_data_alloc((text->len ? text->len : 1) * sizeof(uint32_t));
    parser.len = 0;
    parser.pos = 0;
    parser.line = 1;
    for (size_t i = 0; i < text->len;) {
        uint32_t cp;
        i += m_rt_data_utf8_lenient(text->data, text->len, i, &cp);
        parser.chars[parser.len++] = cp;
    }
    MToml *root = m_rt_toml_new(M_TOML_TABLE);
    MStr **current_path = NULL;
    size_t current_count = 0;
    bool success = true;
    while (true) {
        m_rt_toml_skip_blank(&parser);
        if (parser.pos >= parser.len) break;
        if (parser.chars[parser.pos] == '[') {
            m_rt_toml_bump(&parser);
            bool array_table = false;
            if (parser.pos < parser.len && parser.chars[parser.pos] == '[') {
                m_rt_toml_bump(&parser);
                array_table = true;
            }
            MStr **path = NULL;
            size_t count = 0;
            if (!m_rt_toml_parse_key_path(&parser, &path, &count)) {
                success = false;
                break;
            }
            m_rt_toml_skip_spaces(&parser);
            if (parser.pos >= parser.len || m_rt_toml_bump(&parser) != ']') {
                m_rt_toml_fail(&parser, "expected `]` after table header");
                free(path);
                success = false;
                break;
            }
            if (array_table &&
                (parser.pos >= parser.len || m_rt_toml_bump(&parser) != ']')) {
                m_rt_toml_fail(&parser, "expected `]]` after array table header");
                free(path);
                success = false;
                break;
            }
            if (!m_rt_toml_expect_end_of_line(&parser) ||
                !m_rt_toml_ensure_table(&parser, root, path, count, array_table)) {
                free(path);
                success = false;
                break;
            }
            free(current_path);
            current_path = path;
            current_count = count;
        } else {
            MStr **path = NULL;
            size_t count = 0;
            if (!m_rt_toml_parse_key_path(&parser, &path, &count)) {
                success = false;
                break;
            }
            m_rt_toml_skip_spaces(&parser);
            if (parser.pos >= parser.len || m_rt_toml_bump(&parser) != '=') {
                free(path);
                m_rt_toml_fail(&parser, "expected `=` after a key");
                success = false;
                break;
            }
            m_rt_toml_skip_spaces(&parser);
            MToml *value = NULL;
            if (!m_rt_toml_parse_value(&parser, &value) ||
                !m_rt_toml_expect_end_of_line(&parser)) {
                free(path);
                success = false;
                break;
            }
            MStr **full = (MStr **)m_rt_data_alloc((current_count + count) * sizeof(MStr *));
            for (size_t i = 0; i < current_count; i++) full[i] = current_path[i];
            for (size_t i = 0; i < count; i++) full[current_count + i] = path[i];
            bool inserted = m_rt_toml_insert_path(&parser, root, full, current_count + count, value);
            free(full);
            free(path);
            if (!inserted) {
                success = false;
                break;
            }
        }
    }
    free(current_path);
    m_rt_toml_free_chars(&parser);
    if (!success) {
        if (ok) *ok = false;
        return NULL;
    }
    if (ok) *ok = true;
    return m_rt_toml_into_json(root);
}

/* TOML formatting */

static void m_rt_toml_key_into(MBuf *out, MStr *key) {
    bool simple = key->len > 0;
    for (size_t i = 0; i < key->len && simple; i++) {
        unsigned char ch = (unsigned char)key->data[i];
        if (!((ch >= '0' && ch <= '9') || (ch >= 'A' && ch <= 'Z') ||
              (ch >= 'a' && ch <= 'z') || ch == '_' || ch == '-')) {
            simple = false;
        }
    }
    if (simple) {
        m_buf_push(out, key->data, key->len);
        return;
    }
    m_rt_json_quote(out, key);
}

static bool m_rt_toml_value_into(MBuf *out, MJson *value) {
    switch (value->kind) {
        case M_JSON_NULL:
            m_rt_data_set_error("TOML has no null value");
            return false;
        case M_JSON_BOOL:
            m_rt_data_buf_push_cstr(out, value->boolean ? "true" : "false");
            return true;
        case M_JSON_NUMBER: {
            double parsed;
            if (!m_rt_json_parse_f64_text(value->number->data, value->number->len, &parsed)) {
                m_rt_data_set_error("invalid TOML number `%s`", value->number->data);
                return false;
            }
            m_buf_push(out, value->number->data, value->number->len);
            return true;
        }
        case M_JSON_TEXT:
            m_rt_json_quote(out, value->text);
            return true;
        case M_JSON_ARRAY: {
            m_rt_data_buf_push_char(out, '[');
            for (size_t i = 0; i < value->array.len; i++) {
                if (i) m_rt_data_buf_push_cstr(out, ", ");
                if (!m_rt_toml_value_into(out, value->array.items[i])) return false;
            }
            m_rt_data_buf_push_char(out, ']');
            return true;
        }
        case M_JSON_OBJECT: {
            m_rt_data_buf_push_cstr(out, "{ ");
            for (size_t i = 0; i < value->object.len; i++) {
                if (i) m_rt_data_buf_push_cstr(out, ", ");
                m_rt_toml_key_into(out, value->object.keys[i]);
                m_rt_data_buf_push_cstr(out, " = ");
                if (!m_rt_toml_value_into(out, value->object.values[i])) return false;
            }
            m_rt_data_buf_push_cstr(out, " }");
            return true;
        }
    }
    return false;
}

static MStr *m_rt_format_toml(MJson *value, bool *ok) {
    if (!value || value->kind != M_JSON_OBJECT) {
        m_rt_data_set_error("TOML output requires an object at the top level");
        if (ok) *ok = false;
        return NULL;
    }
    MBuf out;
    memset(&out, 0, sizeof out);
    MStr **nested_keys = NULL;
    MJson **nested_values = NULL;
    size_t nested_count = 0;
    for (size_t i = 0; i < value->object.len; i++) {
        MJson *item = value->object.values[i];
        if (item->kind == M_JSON_OBJECT) {
            nested_keys = (MStr **)m_rt_data_realloc(nested_keys, (nested_count + 1) * sizeof(MStr *));
            nested_values =
                (MJson **)m_rt_data_realloc(nested_values, (nested_count + 1) * sizeof(MJson *));
            nested_keys[nested_count] = value->object.keys[i];
            nested_values[nested_count] = item;
            nested_count++;
        } else {
            m_rt_toml_key_into(&out, value->object.keys[i]);
            m_rt_data_buf_push_cstr(&out, " = ");
            if (!m_rt_toml_value_into(&out, item)) {
                free(nested_keys);
                free(nested_values);
                free(out.data);
                if (ok) *ok = false;
                return NULL;
            }
            m_rt_data_buf_push_char(&out, '\n');
        }
    }
    for (size_t n = 0; n < nested_count; n++) {
        m_rt_data_buf_push_char(&out, '\n');
        m_rt_data_buf_push_char(&out, '[');
        m_rt_toml_key_into(&out, nested_keys[n]);
        m_rt_data_buf_push_cstr(&out, "]\n");
        MJson *inner = nested_values[n];
        for (size_t i = 0; i < inner->object.len; i++) {
            m_rt_toml_key_into(&out, inner->object.keys[i]);
            m_rt_data_buf_push_cstr(&out, " = ");
            if (!m_rt_toml_value_into(&out, inner->object.values[i])) {
                free(nested_keys);
                free(nested_values);
                free(out.data);
                if (ok) *ok = false;
                return NULL;
            }
            m_rt_data_buf_push_char(&out, '\n');
        }
    }
    free(nested_keys);
    free(nested_values);
    if (ok) *ok = true;
    return m_buf_text(&out);
}

/* ------------------------------------------------------------------------ */
/* XML                                                                      */
/* ------------------------------------------------------------------------ */

typedef struct MXmlParser {
    uint32_t *chars;
    size_t len;
    size_t pos;
    size_t line;
} MXmlParser;

static bool m_rt_xml_fail(MXmlParser *parser, const char *format, ...) {
    char message[256];
    va_list args;
    va_start(args, format);
    vsnprintf(message, sizeof message, format, args);
    va_end(args);
    m_rt_data_set_error("line %zu: %s", parser->line, message);
    return false;
}

static bool m_rt_xml_starts_with(MXmlParser *parser, const char *word) {
    size_t count = strlen(word);
    if (parser->pos + count > parser->len) return false;
    for (size_t i = 0; i < count; i++) {
        if (parser->chars[parser->pos + i] != (unsigned char)word[i]) return false;
    }
    return true;
}

static bool m_rt_xml_bump(MXmlParser *parser, uint32_t *out) {
    if (parser->pos >= parser->len) return false;
    uint32_t ch = parser->chars[parser->pos++];
    if (ch == '\n') parser->line++;
    if (out) *out = ch;
    return true;
}

static void m_rt_xml_skip_ws(MXmlParser *parser) {
    while (parser->pos < parser->len) {
        uint32_t ch = parser->chars[parser->pos];
        if (ch == ' ' || ch == '\t' || ch == '\r' || ch == '\n') parser->pos++;
        else break;
    }
}

static bool m_rt_xml_expect(MXmlParser *parser, const char *word) {
    if (m_rt_xml_starts_with(parser, word)) {
        for (size_t i = 0; i < strlen(word); i++) m_rt_xml_bump(parser, NULL);
        return true;
    }
    return m_rt_xml_fail(parser, "expected `%s`", word);
}

static bool m_rt_xml_skip_misc(MXmlParser *parser) {
    while (true) {
        m_rt_xml_skip_ws(parser);
        if (m_rt_xml_starts_with(parser, "<?")) {
            m_rt_xml_bump(parser, NULL);
            m_rt_xml_bump(parser, NULL);
            while (true) {
                if (parser->pos >= parser->len) {
                    return m_rt_xml_fail(parser, "unterminated processing instruction");
                }
                if (m_rt_xml_starts_with(parser, "?>")) {
                    m_rt_xml_bump(parser, NULL);
                    m_rt_xml_bump(parser, NULL);
                    break;
                }
                m_rt_xml_bump(parser, NULL);
            }
        } else if (m_rt_xml_starts_with(parser, "<!--")) {
            if (!m_rt_xml_expect(parser, "<!--")) return false;
            while (true) {
                if (parser->pos >= parser->len) return m_rt_xml_fail(parser, "unterminated comment");
                if (m_rt_xml_starts_with(parser, "-->")) {
                    if (!m_rt_xml_expect(parser, "-->")) return false;
                    break;
                }
                m_rt_xml_bump(parser, NULL);
            }
        } else if (m_rt_xml_starts_with(parser, "<!DOCTYPE")) {
            uint32_t ch;
            while (m_rt_xml_bump(parser, &ch)) {
                if (ch == '>') break;
            }
        } else {
            break;
        }
    }
    return true;
}

static bool m_rt_xml_is_name_start(uint32_t cp) {
    return (cp >= 'A' && cp <= 'Z') || (cp >= 'a' && cp <= 'z') || cp == '_' || cp == ':';
}

static bool m_rt_xml_is_name_char(uint32_t cp) {
    return (cp >= 'A' && cp <= 'Z') || (cp >= 'a' && cp <= 'z') || (cp >= '0' && cp <= '9') ||
           cp == '_' || cp == '-' || cp == '.' || cp == ':';
}

static bool m_rt_xml_parse_name(MXmlParser *parser, MStr **out) {
    if (parser->pos >= parser->len) return m_rt_xml_fail(parser, "expected a name");
    uint32_t first = parser->chars[parser->pos];
    if (!m_rt_xml_is_name_start(first)) {
        return m_rt_xml_fail(parser, "invalid name character `%c`", (char)first);
    }
    MBuf buffer;
    memset(&buffer, 0, sizeof buffer);
    m_rt_data_buf_push_cp(&buffer, first);
    m_rt_xml_bump(parser, NULL);
    while (parser->pos < parser->len && m_rt_xml_is_name_char(parser->chars[parser->pos])) {
        m_rt_data_buf_push_cp(&buffer, parser->chars[parser->pos]);
        parser->pos++;
    }
    *out = m_buf_text(&buffer);
    return true;
}

static bool m_rt_xml_decode_entity(MXmlParser *parser, MStr *name, MStr **out) {
    if (m_text_eq(name, m_text("amp"))) {
        *out = m_text("&");
        return true;
    }
    if (m_text_eq(name, m_text("lt"))) {
        *out = m_text("<");
        return true;
    }
    if (m_text_eq(name, m_text("gt"))) {
        *out = m_text(">");
        return true;
    }
    if (m_text_eq(name, m_text("quot"))) {
        *out = m_text("\"");
        return true;
    }
    if (m_text_eq(name, m_text("apos"))) {
        *out = m_text("'");
        return true;
    }
    if (name->len >= 2 && name->data[0] == '#' &&
        (name->data[1] == 'x' || name->data[1] == 'X')) {
        uint32_t value = 0;
        if (name->len == 2) return m_rt_xml_fail(parser, "invalid entity `&%s;`", name->data);
        for (size_t i = 2; i < name->len; i++) {
            char c = name->data[i];
            uint32_t digit;
            if (c >= '0' && c <= '9') digit = (uint32_t)(c - '0');
            else if (c >= 'a' && c <= 'f') digit = (uint32_t)(c - 'a' + 10);
            else if (c >= 'A' && c <= 'F') digit = (uint32_t)(c - 'A' + 10);
            else return m_rt_xml_fail(parser, "invalid entity `&%s;`", name->data);
            if (value > 0x10FFFF) return m_rt_xml_fail(parser, "invalid entity `&%s;`", name->data);
            value = value * 16 + digit;
        }
        if (value > 0x10FFFF || (value >= 0xD800 && value <= 0xDFFF)) {
            return m_rt_xml_fail(parser, "invalid entity `&%s;`", name->data);
        }
        MBuf buffer;
        memset(&buffer, 0, sizeof buffer);
        m_rt_data_buf_push_cp(&buffer, value);
        *out = m_buf_text(&buffer);
        return true;
    }
    if (name->len >= 1 && name->data[0] == '#') {
        uint32_t value = 0;
        if (name->len == 1) return m_rt_xml_fail(parser, "invalid entity `&%s;`", name->data);
        for (size_t i = 1; i < name->len; i++) {
            char c = name->data[i];
            if (c < '0' || c > '9') return m_rt_xml_fail(parser, "invalid entity `&%s;`", name->data);
            if (value > 0x10FFFF) return m_rt_xml_fail(parser, "invalid entity `&%s;`", name->data);
            value = value * 10 + (uint32_t)(c - '0');
        }
        if (value > 0x10FFFF || (value >= 0xD800 && value <= 0xDFFF)) {
            return m_rt_xml_fail(parser, "invalid entity `&%s;`", name->data);
        }
        MBuf buffer;
        memset(&buffer, 0, sizeof buffer);
        m_rt_data_buf_push_cp(&buffer, value);
        *out = m_buf_text(&buffer);
        return true;
    }
    return m_rt_xml_fail(parser, "unknown entity `&%s;`", name->data);
}

static bool m_rt_xml_decode_entities(MXmlParser *parser, MStr *raw, MStr **out) {
    MBuf buffer;
    memset(&buffer, 0, sizeof buffer);
    size_t i = 0;
    while (i < raw->len) {
        if (raw->data[i] != '&') {
            m_rt_data_buf_push_char(&buffer, raw->data[i]);
            i++;
            continue;
        }
        size_t start = i + 1;
        size_t end = start;
        while (end < raw->len && raw->data[end] != ';') end++;
        if (end >= raw->len) {
            free(buffer.data);
            return m_rt_xml_fail(parser, "unterminated entity reference");
        }
        MStr *name = m_text_n(raw->data + start, end - start);
        MStr *decoded = NULL;
        if (!m_rt_xml_decode_entity(parser, name, &decoded)) {
            free(buffer.data);
            return false;
        }
        m_buf_push(&buffer, decoded->data, decoded->len);
        i = end + 1;
    }
    *out = m_buf_text(&buffer);
    return true;
}

static MJson *m_rt_xml_node(MStr *tag, MStr **attr_keys, MJson **attr_values, size_t attr_count,
                            MJson **children, size_t child_count, MStr *text) {
    MStr *field_keys[4];
    MJson *field_values[4];
    field_keys[0] = m_text("tag");
    field_values[0] = m_rt_json_text(tag);
    field_keys[1] = m_text("attributes");
    field_values[1] = m_rt_json_object(attr_count, attr_keys, attr_values);
    field_keys[2] = m_text("children");
    field_values[2] = m_rt_json_array(child_count, children);
    field_keys[3] = m_text("text");
    field_values[3] = m_rt_json_text(text);
    return m_rt_json_object(4, field_keys, field_values);
}

static bool m_rt_xml_parse_element(MXmlParser *parser, MJson **out) {
    uint32_t ch;
    if (!m_rt_xml_bump(parser, &ch) || ch != '<') return m_rt_xml_fail(parser, "expected `<`");
    MStr *tag = NULL;
    if (!m_rt_xml_parse_name(parser, &tag)) return false;
    MStr **attr_keys = NULL;
    MJson **attr_values = NULL;
    size_t attr_count = 0;
    while (true) {
        m_rt_xml_skip_ws(parser);
        if (parser->pos >= parser->len) {
            free(attr_keys);
            free(attr_values);
            return m_rt_xml_fail(parser, "unterminated start tag");
        }
        uint32_t next = parser->chars[parser->pos];
        if (next == '/') {
            m_rt_xml_bump(parser, NULL);
            if (!m_rt_xml_bump(parser, &ch) || ch != '>') {
                free(attr_keys);
                free(attr_values);
                return m_rt_xml_fail(parser, "expected `>` after `/`");
            }
            *out = m_rt_xml_node(tag, attr_keys, attr_values, attr_count, NULL, 0, m_text(""));
            free(attr_keys);
            free(attr_values);
            return true;
        }
        if (next == '>') {
            m_rt_xml_bump(parser, NULL);
            break;
        }
        MStr *name = NULL;
        if (!m_rt_xml_parse_name(parser, &name)) {
            free(attr_keys);
            free(attr_values);
            return false;
        }
        m_rt_xml_skip_ws(parser);
        if (!m_rt_xml_bump(parser, &ch) || ch != '=') {
            free(attr_keys);
            free(attr_values);
            return m_rt_xml_fail(parser, "expected `=` after attribute `%s`", name->data);
        }
        m_rt_xml_skip_ws(parser);
        if (!m_rt_xml_bump(parser, &ch) || (ch != '"' && ch != '\'')) {
            free(attr_keys);
            free(attr_values);
            return m_rt_xml_fail(parser, "attribute `%s` needs a quoted value", name->data);
        }
        uint32_t quote = ch;
        MBuf raw;
        memset(&raw, 0, sizeof raw);
        while (true) {
            if (!m_rt_xml_bump(parser, &ch)) {
                free(raw.data);
                free(attr_keys);
                free(attr_values);
                return m_rt_xml_fail(parser, "unterminated attribute value");
            }
            if (ch == quote) break;
            m_rt_data_buf_push_cp(&raw, ch);
        }
        for (size_t i = 0; i < attr_count; i++) {
            if (m_text_eq(attr_keys[i], name)) {
                free(raw.data);
                free(attr_keys);
                free(attr_values);
                return m_rt_xml_fail(parser, "duplicate attribute `%s`", name->data);
            }
        }
        MStr *decoded = NULL;
        if (!m_rt_xml_decode_entities(parser, m_buf_text(&raw), &decoded)) {
            free(attr_keys);
            free(attr_values);
            return false;
        }
        attr_keys = (MStr **)m_rt_data_realloc(attr_keys, (attr_count + 1) * sizeof(MStr *));
        attr_values = (MJson **)m_rt_data_realloc(attr_values, (attr_count + 1) * sizeof(MJson *));
        attr_keys[attr_count] = name;
        attr_values[attr_count] = m_rt_json_text(decoded);
        attr_count++;
    }
    MJson **children = NULL;
    size_t child_count = 0;
    MBuf text;
    memset(&text, 0, sizeof text);
    while (true) {
        if (parser->pos >= parser->len) {
            free(text.data);
            free(children);
            free(attr_keys);
            free(attr_values);
            return m_rt_xml_fail(parser, "unclosed element `<%s>`", tag->data);
        }
        uint32_t current = parser->chars[parser->pos];
        if (current == '<') {
            if (m_rt_xml_starts_with(parser, "</")) {
                m_rt_xml_bump(parser, NULL);
                m_rt_xml_bump(parser, NULL);
                MStr *close = NULL;
                if (!m_rt_xml_parse_name(parser, &close)) {
                    free(text.data);
                    free(children);
                    free(attr_keys);
                    free(attr_values);
                    return false;
                }
                m_rt_xml_skip_ws(parser);
                if (!m_rt_xml_bump(parser, &ch) || ch != '>') {
                    free(text.data);
                    free(children);
                    free(attr_keys);
                    free(attr_values);
                    return m_rt_xml_fail(parser, "expected `>` after closing tag `%s`", close->data);
                }
                if (!m_text_eq(close, tag)) {
                    free(text.data);
                    free(children);
                    free(attr_keys);
                    free(attr_values);
                    return m_rt_xml_fail(parser, "closing tag `</%s>` does not match `<%s>`",
                                        close->data, tag->data);
                }
                break;
            } else if (m_rt_xml_starts_with(parser, "<!--")) {
                if (!m_rt_xml_expect(parser, "<!--")) {
                    free(text.data);
                    free(children);
                    free(attr_keys);
                    free(attr_values);
                    return false;
                }
                while (true) {
                    if (parser->pos >= parser->len) {
                        free(text.data);
                        free(children);
                        free(attr_keys);
                        free(attr_values);
                        return m_rt_xml_fail(parser, "unterminated comment");
                    }
                    if (m_rt_xml_starts_with(parser, "-->")) {
                        if (!m_rt_xml_expect(parser, "-->")) {
                            free(text.data);
                            free(children);
                            free(attr_keys);
                            free(attr_values);
                            return false;
                        }
                        break;
                    }
                    m_rt_xml_bump(parser, NULL);
                }
            } else if (m_rt_xml_starts_with(parser, "<![CDATA[")) {
                if (!m_rt_xml_expect(parser, "<![CDATA[")) {
                    free(text.data);
                    free(children);
                    free(attr_keys);
                    free(attr_values);
                    return false;
                }
                while (true) {
                    if (parser->pos >= parser->len) {
                        free(text.data);
                        free(children);
                        free(attr_keys);
                        free(attr_values);
                        return m_rt_xml_fail(parser, "unterminated CDATA section");
                    }
                    if (m_rt_xml_starts_with(parser, "]]>")) {
                        if (!m_rt_xml_expect(parser, "]]>")) {
                            free(text.data);
                            free(children);
                            free(attr_keys);
                            free(attr_values);
                            return false;
                        }
                        break;
                    }
                    if (m_rt_xml_bump(parser, &ch)) m_rt_data_buf_push_cp(&text, ch);
                }
            } else if (m_rt_xml_starts_with(parser, "<?")) {
                m_rt_xml_bump(parser, NULL);
                m_rt_xml_bump(parser, NULL);
                while (true) {
                    if (parser->pos >= parser->len) {
                        free(text.data);
                        free(children);
                        free(attr_keys);
                        free(attr_values);
                        return m_rt_xml_fail(parser, "unterminated processing instruction");
                    }
                    if (m_rt_xml_starts_with(parser, "?>")) {
                        m_rt_xml_bump(parser, NULL);
                        m_rt_xml_bump(parser, NULL);
                        break;
                    }
                    m_rt_xml_bump(parser, NULL);
                }
            } else {
                MJson *child = NULL;
                if (!m_rt_xml_parse_element(parser, &child)) {
                    free(text.data);
                    free(children);
                    free(attr_keys);
                    free(attr_values);
                    return false;
                }
                children = (MJson **)m_rt_data_realloc(children, (child_count + 1) * sizeof(MJson *));
                children[child_count++] = child;
            }
        } else if (current == '&') {
            m_rt_xml_bump(parser, NULL);
            MBuf name_buffer;
            memset(&name_buffer, 0, sizeof name_buffer);
            while (true) {
                if (!m_rt_xml_bump(parser, &ch)) {
                    free(name_buffer.data);
                    free(text.data);
                    free(children);
                    free(attr_keys);
                    free(attr_values);
                    return m_rt_xml_fail(parser, "unterminated entity reference");
                }
                if (ch == ';') break;
                if (ch == '<' || ch == '&' || ch == ' ' || ch == '\t' || ch == '\n' || ch == '\r') {
                    free(name_buffer.data);
                    free(text.data);
                    free(children);
                    free(attr_keys);
                    free(attr_values);
                    return m_rt_xml_fail(parser, "invalid entity reference");
                }
                m_rt_data_buf_push_cp(&name_buffer, ch);
            }
            MStr *decoded = NULL;
            if (!m_rt_xml_decode_entity(parser, m_buf_text(&name_buffer), &decoded)) {
                free(text.data);
                free(children);
                free(attr_keys);
                free(attr_values);
                return false;
            }
            m_buf_push(&text, decoded->data, decoded->len);
        } else {
            m_rt_xml_bump(parser, &ch);
            m_rt_data_buf_push_cp(&text, ch);
        }
    }
    MStr *trimmed = m_buf_text(&text);
    size_t start = 0;
    size_t end = trimmed->len;
    while (start < end && isspace((unsigned char)trimmed->data[start])) start++;
    while (end > start && isspace((unsigned char)trimmed->data[end - 1])) end--;
    MStr *final_text = m_text_n(trimmed->data + start, end - start);
    *out = m_rt_xml_node(tag, attr_keys, attr_values, attr_count, children, child_count, final_text);
    free(children);
    free(attr_keys);
    free(attr_values);
    return true;
}

static MJson *m_rt_parse_xml(MStr *text, bool *ok) {
    MXmlParser parser;
    parser.chars = (uint32_t *)m_rt_data_alloc((text->len ? text->len : 1) * sizeof(uint32_t));
    parser.len = 0;
    parser.pos = 0;
    parser.line = 1;
    for (size_t i = 0; i < text->len;) {
        uint32_t cp;
        i += m_rt_data_utf8_lenient(text->data, text->len, i, &cp);
        parser.chars[parser.len++] = cp;
    }
    bool success = m_rt_xml_skip_misc(&parser);
    if (success) {
        if (parser.pos >= parser.len || parser.chars[parser.pos] != '<') {
            success = m_rt_xml_fail(&parser, "expected a root element");
        } else {
            MJson *root = NULL;
            success = m_rt_xml_parse_element(&parser, &root);
            if (success) {
                success = m_rt_xml_skip_misc(&parser);
                if (success && parser.pos < parser.len) {
                    success = m_rt_xml_fail(&parser, "unexpected text `%c` after the root element",
                                            (char)parser.chars[parser.pos]);
                }
                if (success) {
                    free(parser.chars);
                    if (ok) *ok = true;
                    return root;
                }
            }
        }
    }
    free(parser.chars);
    if (ok) *ok = false;
    return NULL;
}

/* XML formatting and escaping */

static void m_rt_xml_escape_text_into(MBuf *out, MStr *text) {
    for (size_t i = 0; i < text->len; i++) {
        char c = text->data[i];
        switch (c) {
            case '&': m_rt_data_buf_push_cstr(out, "&amp;"); break;
            case '<': m_rt_data_buf_push_cstr(out, "&lt;"); break;
            case '>': m_rt_data_buf_push_cstr(out, "&gt;"); break;
            default: m_rt_data_buf_push_char(out, c); break;
        }
    }
}

static void m_rt_xml_escape_attr_into(MBuf *out, MStr *text) {
    for (size_t i = 0; i < text->len; i++) {
        char c = text->data[i];
        switch (c) {
            case '&': m_rt_data_buf_push_cstr(out, "&amp;"); break;
            case '<': m_rt_data_buf_push_cstr(out, "&lt;"); break;
            case '>': m_rt_data_buf_push_cstr(out, "&gt;"); break;
            case '"': m_rt_data_buf_push_cstr(out, "&quot;"); break;
            case '\'': m_rt_data_buf_push_cstr(out, "&apos;"); break;
            default: m_rt_data_buf_push_char(out, c); break;
        }
    }
}

static MStr *m_rt_xml_escape(MStr *text) {
    MBuf out;
    memset(&out, 0, sizeof out);
    for (size_t i = 0; i < text->len; i++) {
        char c = text->data[i];
        switch (c) {
            case '&': m_rt_data_buf_push_cstr(&out, "&amp;"); break;
            case '<': m_rt_data_buf_push_cstr(&out, "&lt;"); break;
            case '>': m_rt_data_buf_push_cstr(&out, "&gt;"); break;
            case '"': m_rt_data_buf_push_cstr(&out, "&quot;"); break;
            case '\'': m_rt_data_buf_push_cstr(&out, "&apos;"); break;
            default: m_rt_data_buf_push_char(&out, c); break;
        }
    }
    return m_buf_text(&out);
}

static MStr *m_rt_xml_unescape(MStr *text) {
    MBuf first;
    memset(&first, 0, sizeof first);
    for (size_t i = 0; i < text->len;) {
        if (i + 4 <= text->len && memcmp(text->data + i, "&lt;", 4) == 0) {
            m_rt_data_buf_push_char(&first, '<');
            i += 4;
        } else if (i + 4 <= text->len && memcmp(text->data + i, "&gt;", 4) == 0) {
            m_rt_data_buf_push_char(&first, '>');
            i += 4;
        } else if (i + 6 <= text->len && memcmp(text->data + i, "&quot;", 6) == 0) {
            m_rt_data_buf_push_char(&first, '"');
            i += 6;
        } else if (i + 6 <= text->len && memcmp(text->data + i, "&apos;", 6) == 0) {
            m_rt_data_buf_push_char(&first, '\'');
            i += 6;
        } else {
            m_rt_data_buf_push_char(&first, text->data[i]);
            i++;
        }
    }
    MStr *middle = m_buf_text(&first);
    MBuf final;
    memset(&final, 0, sizeof final);
    for (size_t i = 0; i < middle->len;) {
        if (i + 5 <= middle->len && memcmp(middle->data + i, "&amp;", 5) == 0) {
            m_rt_data_buf_push_char(&final, '&');
            i += 5;
        } else {
            m_rt_data_buf_push_char(&final, middle->data[i]);
            i++;
        }
    }
    return m_buf_text(&final);
}

static bool m_rt_xml_write_node(MBuf *out, MJson *node, size_t depth) {
    MJsonObject *fields = m_rt_json_get_object_value(node);
    if (!fields) {
        m_rt_data_set_error("XML nodes must be objects");
        return false;
    }
    MStr *key_tag = m_text("tag");
    MStr *key_attributes = m_text("attributes");
    MStr *key_children = m_text("children");
    MStr *key_text = m_text("text");
    MStr *tag = NULL;
    if (!m_rt_json_field_text(node, key_tag, &tag)) {
        if (!m_rt_json_has(node, key_tag)) {
            m_rt_data_set_error("XML node is missing `tag`");
        } else {
            m_rt_data_set_error("XML node `tag` must be text");
        }
        return false;
    }
    if (tag->len == 0) {
        m_rt_data_set_error("invalid XML tag `%s`", tag->data);
        return false;
    }
    uint32_t first;
    m_rt_data_utf8_lenient(tag->data, tag->len, 0, &first);
    if (!m_rt_xml_is_name_start(first)) {
        m_rt_data_set_error("invalid XML tag `%s`", tag->data);
        return false;
    }
    if (!m_rt_json_has(node, key_attributes)) {
        m_rt_data_set_error("XML node is missing `attributes`");
        return false;
    }
    MJsonObject *attributes = m_rt_json_field_object(node, key_attributes);
    if (!attributes) {
        m_rt_data_set_error("XML node `attributes` must be an object");
        return false;
    }
    if (!m_rt_json_has(node, key_children)) {
        m_rt_data_set_error("XML node is missing `children`");
        return false;
    }
    MJsonList *children = m_rt_json_field_array(node, key_children);
    if (!children) {
        m_rt_data_set_error("XML node `children` must be an array");
        return false;
    }
    MStr *text = NULL;
    if (!m_rt_json_field_text(node, key_text, &text)) {
        if (!m_rt_json_has(node, key_text)) {
            m_rt_data_set_error("XML node is missing `text`");
        } else {
            m_rt_data_set_error("XML node `text` must be text");
        }
        return false;
    }
    for (size_t i = 0; i < depth; i++) m_rt_data_buf_push_cstr(out, "  ");
    m_rt_data_buf_push_char(out, '<');
    m_buf_push(out, tag->data, tag->len);
    for (size_t i = 0; i < attributes->len; i++) {
        MStr *value = NULL;
        if (!m_rt_json_get_text_value(attributes->values[i], &value)) {
            m_rt_data_set_error("attribute `%s` must be text", attributes->keys[i]->data);
            return false;
        }
        m_rt_data_buf_push_char(out, ' ');
        m_buf_push(out, attributes->keys[i]->data, attributes->keys[i]->len);
        m_rt_data_buf_push_cstr(out, "=\"");
        m_rt_xml_escape_attr_into(out, value);
        m_rt_data_buf_push_char(out, '"');
    }
    if (children->len == 0 && text->len == 0) {
        m_rt_data_buf_push_cstr(out, "/>\n");
        return true;
    }
    m_rt_data_buf_push_char(out, '>');
    if (children->len == 0) {
        m_rt_xml_escape_text_into(out, text);
        m_rt_data_buf_push_cstr(out, "</");
        m_buf_push(out, tag->data, tag->len);
        m_rt_data_buf_push_cstr(out, ">\n");
        return true;
    }
    m_rt_data_buf_push_char(out, '\n');
    if (text->len > 0) {
        for (size_t i = 0; i < depth + 1; i++) m_rt_data_buf_push_cstr(out, "  ");
        m_rt_xml_escape_text_into(out, text);
        m_rt_data_buf_push_char(out, '\n');
    }
    for (size_t i = 0; i < children->len; i++) {
        if (!m_rt_xml_write_node(out, children->items[i], depth + 1)) return false;
    }
    for (size_t i = 0; i < depth; i++) m_rt_data_buf_push_cstr(out, "  ");
    m_rt_data_buf_push_cstr(out, "</");
    m_buf_push(out, tag->data, tag->len);
    m_rt_data_buf_push_cstr(out, ">\n");
    return true;
}

static MStr *m_rt_format_xml(MJson *root, bool *ok) {
    MBuf out;
    memset(&out, 0, sizeof out);
    if (!m_rt_xml_write_node(&out, root, 0)) {
        free(out.data);
        if (ok) *ok = false;
        return NULL;
    }
    if (ok) *ok = true;
    return m_buf_text(&out);
}

/* ------------------------------------------------------------------------ */
/* JSON Lines                                                               */
/* ------------------------------------------------------------------------ */

static MJsonList m_rt_parse_json_lines(MStr *text, bool *ok) {
    MJsonList list;
    list.len = 0;
    list.items = NULL;
    size_t pos = 0;
    size_t line = 0;
    while (pos < text->len) {
        size_t start = pos;
        while (pos < text->len && text->data[pos] != '\n') pos++;
        size_t end = pos;
        if (end > start && text->data[end - 1] == '\r') end--;
        line++;
        if (pos < text->len && text->data[pos] == '\n') pos++;
        while (start < end && isspace((unsigned char)text->data[start])) start++;
        while (end > start && isspace((unsigned char)text->data[end - 1])) end--;
        if (start == end) continue;
        MStr *line_text = m_text_n(text->data + start, end - start);
        bool parsed_ok = false;
        MJson *value = m_rt_json_parse(line_text, &parsed_ok);
        if (!parsed_ok) {
            char inner[512];
            snprintf(inner, sizeof inner, "%s", m_rt_data_error);
            m_rt_data_set_error("line %zu: %s", line, inner);
            if (ok) *ok = false;
            free(list.items);
            list.items = NULL;
            list.len = 0;
            return list;
        }
        list.items = (MJson **)m_rt_data_realloc(list.items, (list.len + 1) * sizeof(MJson *));
        list.items[list.len++] = value;
    }
    if (ok) *ok = true;
    return list;
}

static MStr *m_rt_format_json_lines(MJsonList items) {
    MBuf out;
    memset(&out, 0, sizeof out);
    for (size_t i = 0; i < items.len; i++) {
        m_rt_json_write(&out, items.items[i], false, 0);
        m_rt_data_buf_push_char(&out, '\n');
    }
    return m_buf_text(&out);
}

static MStr *m_rt_format_json_lines_json(MJson *value, bool *ok) {
    MJsonList *list = m_rt_json_get_array_value(value);
    if (!list) {
        m_rt_data_set_error("formatJsonLines needs Json elements");
        if (ok) *ok = false;
        return NULL;
    }
    if (ok) *ok = true;
    return m_rt_format_json_lines(*list);
}
