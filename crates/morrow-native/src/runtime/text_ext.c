/* Morrow native runtime: extended text, Unicode codecs and the regex engine.
 *
 * This file is concatenated after runtime/core.c in the same translation
 * unit. It uses the core types (MStr, MIntList, MStrList, MBuf) and the core
 * helpers (m_text, m_text_n, m_buf_push, m_buf_text, m_text_list,
 * m_text_list_push_native). Every public symbol starts with `m_rt_` and every
 * function is `static`.
 *
 * Error reporting: functions that mirror a Morrow `Result<_, ParseError>`
 * return a boolean `ok` flag through a pointer. On failure they also store a
 * message in the file-local `m_rt_err`; callers building a
 * `ParseError.Invalid(message)` value read it with `m_rt_error()`.
 *
 * Interpreter parity:
 *  - UTF-8/UTF-16/UTF-32, hex, Base64 and URL codecs follow
 *    crates/morrow-interpreter/src/{lib,stdlib,stdlib_ext}.rs.
 *  - NFC/NFD/stripAccents use the same Latin accent table and composition
 *    pairs as stdlib_ext.rs.
 *  - Character classification covers ASCII, Latin-1, Latin Extended-A,
 *    Greek, Cyrillic, Hebrew, Arabic, Devanagari, kana, Hangul and CJK.
 *    Rust's Unicode tables are larger; gaps are noted in
 *    docs/backends.md when relevant.
 *  - The regex engine is a direct port of regex_engine.rs (leftmost-first
 *    backtracking with character indexes, save slots, loop marks and the
 *    5,000,000 step budget). Supported syntax: literals, `.` (not newline),
 *    `^`/`$`, classes `[abc] [^a-z] [-a] []a]`, escapes `\d \D \w \W \s \S
 *    \n \r \t` and escaped metacharacters, alternation, capturing and
 *    non-capturing groups, greedy and lazy `* + ? {m} {m,} {m,n}`, bounded
 *    repetitions up to 1000 and non-empty split rules.
 */

#include <stdarg.h>

/* ------------------------------------------------------------------------- */
/* Last parse error message                                                  */
/* ------------------------------------------------------------------------- */

static MStr *m_rt_err = NULL;

static void m_rt_clear_error(void) {
    m_rt_err = NULL;
}

static void m_rt_set_error(const char *fmt, ...) {
    char buffer[512];
    va_list args;
    va_start(args, fmt);
    vsnprintf(buffer, sizeof buffer, fmt, args);
    va_end(args);
    m_rt_err = m_text(buffer);
}

static MStr *m_rt_error(void) {
    return m_rt_err ? m_rt_err : m_text("");
}

/* ------------------------------------------------------------------------- */
/* UTF-8 primitives                                                          */
/* ------------------------------------------------------------------------- */

/* Decode one scalar value from `s` at byte offset `pos`. Returns the number
   of bytes consumed, or 0 when the sequence is invalid or truncated. */
static int64_t m_rt_utf8_decode(const char *s, size_t len, size_t pos, uint32_t *out) {
    if (pos >= len) return 0;
    unsigned char first = (unsigned char)s[pos];
    if (first < 0x80) {
        *out = (uint32_t)first;
        return 1;
    }
    int extra;
    uint32_t cp;
    if ((first & 0xE0) == 0xC0) {
        extra = 1;
        cp = (uint32_t)(first & 0x1F);
    } else if ((first & 0xF0) == 0xE0) {
        extra = 2;
        cp = (uint32_t)(first & 0x0F);
    } else if ((first & 0xF8) == 0xF0) {
        extra = 3;
        cp = (uint32_t)(first & 0x07);
    } else {
        return 0;
    }
    if (pos + 1 + (size_t)extra > len) return 0;
    for (int index = 0; index < extra; index++) {
        unsigned char next = (unsigned char)s[pos + 1 + (size_t)index];
        if ((next & 0xC0) != 0x80) return 0;
        cp = (cp << 6) | (uint32_t)(next & 0x3F);
    }
    if ((extra == 1 && cp < 0x80) || (extra == 2 && cp < 0x800) ||
        (extra == 3 && cp < 0x10000)) {
        return 0;
    }
    if (cp > 0x10FFFF || (cp >= 0xD800 && cp <= 0xDFFF)) return 0;
    *out = cp;
    return 1 + extra;
}

/* Encode one scalar value. `out` needs at most 4 bytes. Returns byte count. */
static size_t m_rt_utf8_encode(uint32_t cp, char *out) {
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

static void m_rt_buf_cp(MBuf *out, uint32_t cp) {
    char bytes[4];
    size_t count = m_rt_utf8_encode(cp, bytes);
    m_buf_push(out, bytes, count);
}

static bool m_rt_text_valid_utf8(MStr *text) {
    size_t pos = 0;
    while (pos < text->len) {
        uint32_t cp = 0;
        int64_t step = m_rt_utf8_decode(text->data, text->len, pos, &cp);
        if (step == 0) return false;
        pos += (size_t)step;
    }
    return true;
}

/* Copy `count` code points of `text` starting at code-point index `start`. */
static MStr *m_rt_text_slice(MStr *text, size_t start, size_t count) {
    MBuf out = {0};
    size_t pos = 0;
    size_t index = 0;
    while (pos < text->len) {
        uint32_t cp = 0;
        int64_t step = m_rt_utf8_decode(text->data, text->len, pos, &cp);
        if (step == 0) {
            m_buf_push(&out, text->data + pos, 1);
            pos++;
            continue;
        }
        if (index >= start && index < start + count) {
            m_buf_push(&out, text->data + pos, (size_t)step);
        }
        if (index >= start + count) break;
        pos += (size_t)step;
        index++;
    }
    return m_buf_text(&out);
}

static bool m_rt_is_ascii_digit(uint32_t cp) {
    return cp >= '0' && cp <= '9';
}

static bool m_rt_is_digit(uint32_t cp) {
    if (cp >= '0' && cp <= '9') return true;
    if (cp == 0xB2 || cp == 0xB3 || cp == 0xB9) return true;
    if (cp >= 0xBC && cp <= 0xBE) return true;
    if (cp >= 0x0660 && cp <= 0x0669) return true;
    if (cp >= 0x06F0 && cp <= 0x06F9) return true;
    if (cp >= 0x0966 && cp <= 0x096F) return true;
    if (cp >= 0x09E6 && cp <= 0x09EF) return true;
    if (cp >= 0x0A66 && cp <= 0x0A6F) return true;
    if (cp >= 0x0AE6 && cp <= 0x0AEF) return true;
    if (cp >= 0x0B66 && cp <= 0x0B6F) return true;
    if (cp >= 0x0BE6 && cp <= 0x0BEF) return true;
    if (cp >= 0x0C66 && cp <= 0x0C6F) return true;
    if (cp >= 0x0CE6 && cp <= 0x0CEF) return true;
    if (cp >= 0x0D66 && cp <= 0x0D6F) return true;
    if (cp >= 0x0E50 && cp <= 0x0E59) return true;
    if (cp >= 0x0ED0 && cp <= 0x0ED9) return true;
    if (cp >= 0x0F20 && cp <= 0x0F29) return true;
    if (cp >= 0x1040 && cp <= 0x1049) return true;
    if (cp >= 0x17E0 && cp <= 0x17E9) return true;
    if (cp >= 0x1810 && cp <= 0x1819) return true;
    if (cp >= 0xFF10 && cp <= 0xFF19) return true;
    return false;
}

static bool m_rt_is_latin_letter(uint32_t cp) {
    if ((cp >= 'A' && cp <= 'Z') || (cp >= 'a' && cp <= 'z')) return true;
    if (cp >= 0xC0 && cp <= 0xD6) return true;
    if (cp >= 0xD8 && cp <= 0xF6) return true;
    if (cp >= 0xF8 && cp <= 0x02AF) return true;
    return false;
}

static bool m_rt_is_greek_letter(uint32_t cp) {
    if (cp < 0x370 || cp > 0x3FF) return false;
    if (cp == 0x374 || cp == 0x375 || cp == 0x37E || cp == 0x384 || cp == 0x385 ||
        cp == 0x387 || cp == 0x3A2) {
        return false;
    }
    return true;
}

static bool m_rt_is_cyrillic_letter(uint32_t cp) {
    return (cp >= 0x400 && cp <= 0x52F && cp != 0x482) ||
           (cp >= 0x2DE0 && cp <= 0x2DFF) || (cp >= 0xA640 && cp <= 0xA66D);
}

static bool m_rt_is_alpha(uint32_t cp) {
    if (m_rt_is_latin_letter(cp)) return true;
    if (m_rt_is_greek_letter(cp)) return true;
    if (m_rt_is_cyrillic_letter(cp)) return true;
    if (cp >= 0x531 && cp <= 0x556) return true;
    if (cp >= 0x5D0 && cp <= 0x5EA) return true;
    if (cp >= 0x620 && cp <= 0x64A) return true;
    if (cp >= 0x904 && cp <= 0x939) return true;
    if (cp >= 0x3041 && cp <= 0x3096) return true;
    if (cp >= 0x30A1 && cp <= 0x30FA) return true;
    if (cp >= 0x4E00 && cp <= 0x9FFF) return true;
    if (cp >= 0xAC00 && cp <= 0xD7A3) return true;
    return false;
}

static bool m_rt_is_alphanumeric(uint32_t cp) {
    return m_rt_is_alpha(cp) || m_rt_is_digit(cp);
}

static bool m_rt_is_whitespace(uint32_t cp) {
    if (cp == ' ' || cp == '\t' || cp == '\n' || cp == '\r' || cp == 0x0B ||
        cp == 0x0C) {
        return true;
    }
    if (cp == 0x85 || cp == 0xA0 || cp == 0x1680) return true;
    if (cp >= 0x2000 && cp <= 0x200A) return true;
    if (cp == 0x2028 || cp == 0x2029 || cp == 0x202F || cp == 0x205F ||
        cp == 0x3000) {
        return true;
    }
    return false;
}

static bool m_rt_is_upper(uint32_t cp) {
    if (cp >= 'A' && cp <= 'Z') return true;
    if (cp >= 0xC0 && cp <= 0xD6) return true;
    if (cp >= 0xD8 && cp <= 0xDE) return true;
    if (cp >= 0x391 && cp <= 0x3AB && cp != 0x3A2) return true;
    if (cp >= 0x410 && cp <= 0x42F) return true;
    /* Common Latin Extended-A upper/lower pairs. */
    if (cp >= 0x100 && cp <= 0x137 && (cp % 2) == 0) return true;
    if (cp >= 0x139 && cp <= 0x148 && (cp % 2) == 1) return true;
    if (cp >= 0x14A && cp <= 0x177 && (cp % 2) == 0) return true;
    if (cp >= 0x179 && cp <= 0x17E && (cp % 2) == 1) return true;
    return false;
}

static bool m_rt_is_lower(uint32_t cp) {
    if (cp >= 'a' && cp <= 'z') return true;
    if (cp == 0xDF || cp == 0xF7) return false;
    if (cp >= 0xDF && cp <= 0xF6) return true;
    if (cp >= 0xF8 && cp <= 0xFF) return true;
    if (cp >= 0x3B1 && cp <= 0x3C9) return true;
    if (cp >= 0x430 && cp <= 0x44F) return true;
    if (cp >= 0x101 && cp <= 0x138 && (cp % 2) == 1) return true;
    if (cp >= 0x13A && cp <= 0x148 && (cp % 2) == 0) return true;
    if (cp >= 0x14B && cp <= 0x177 && (cp % 2) == 1) return true;
    if (cp >= 0x17A && cp <= 0x17E && (cp % 2) == 0) return true;
    return false;
}

static bool m_rt_is_control(uint32_t cp) {
    return (cp <= 0x1F) || (cp >= 0x7F && cp <= 0x9F);
}

static bool m_rt_is_punctuation(uint32_t cp) {
    if (cp <= 0x7F) {
        return (cp >= 0x21 && cp <= 0x2F) || (cp >= 0x3A && cp <= 0x40) ||
               (cp >= 0x5B && cp <= 0x60) || (cp >= 0x7B && cp <= 0x7E);
    }
    return !m_rt_is_alphanumeric(cp) && !m_rt_is_whitespace(cp) &&
           !m_rt_is_control(cp);
}

static uint32_t m_rt_to_upper_cp(uint32_t cp) {
    if (cp >= 'a' && cp <= 'z') return cp - 'a' + 'A';
    if (cp >= 0xE0 && cp <= 0xF6 && cp != 0xF7) return cp - 0x20;
    if (cp >= 0xF8 && cp <= 0xFE) return cp - 0x20;
    if (cp >= 0x3B1 && cp <= 0x3C9 && cp != 0x3C2) return cp - 0x20;
    if (cp >= 0x430 && cp <= 0x44F) return cp - 0x20;
    if (cp >= 0x101 && cp <= 0x138 && (cp % 2) == 1) return cp - 1;
    if (cp >= 0x13A && cp <= 0x148 && (cp % 2) == 0) return cp - 1;
    if (cp >= 0x14B && cp <= 0x177 && (cp % 2) == 1) return cp - 1;
    if (cp >= 0x17A && cp <= 0x17E && (cp % 2) == 0) return cp - 1;
    return cp;
}

static uint32_t m_rt_to_lower_cp(uint32_t cp) {
    if (cp >= 'A' && cp <= 'Z') return cp - 'A' + 'a';
    if (cp >= 0xC0 && cp <= 0xD6) return cp + 0x20;
    if (cp >= 0xD8 && cp <= 0xDE) return cp + 0x20;
    if (cp >= 0x391 && cp <= 0x3A9 && cp != 0x3A2) return cp + 0x20;
    if (cp >= 0x410 && cp <= 0x42F) return cp + 0x20;
    if (cp >= 0x100 && cp <= 0x137 && (cp % 2) == 0) return cp + 1;
    if (cp >= 0x139 && cp <= 0x148 && (cp % 2) == 1) return cp + 1;
    if (cp >= 0x14A && cp <= 0x177 && (cp % 2) == 0) return cp + 1;
    if (cp >= 0x179 && cp <= 0x17E && (cp % 2) == 1) return cp + 1;
    return cp;
}

static MStr *m_rt_text_to_lower(MStr *text) {
    MBuf out = {0};
    size_t pos = 0;
    while (pos < text->len) {
        uint32_t cp = 0;
        int64_t step = m_rt_utf8_decode(text->data, text->len, pos, &cp);
        if (step == 0) {
            m_buf_push(&out, text->data + pos, 1);
            pos++;
            continue;
        }
        m_rt_buf_cp(&out, m_rt_to_lower_cp(cp));
        pos += (size_t)step;
    }
    return m_buf_text(&out);
}

static MStr *m_rt_text_to_upper(MStr *text) {
    MBuf out = {0};
    size_t pos = 0;
    while (pos < text->len) {
        uint32_t cp = 0;
        int64_t step = m_rt_utf8_decode(text->data, text->len, pos, &cp);
        if (step == 0) {
            m_buf_push(&out, text->data + pos, 1);
            pos++;
            continue;
        }
        if (cp == 0xDF) {
            /* German sharp s upper-cases to "SS" in Rust. */
            m_buf_push(&out, "SS", 2);
        } else {
            m_rt_buf_cp(&out, m_rt_to_upper_cp(cp));
        }
        pos += (size_t)step;
    }
    return m_buf_text(&out);
}

static MStr *m_rt_text_reverse(MStr *text) {
    size_t count = (size_t)m_text_char_len(text);
    uint32_t *cps = (uint32_t *)malloc((count ? count : 1) * sizeof(uint32_t));
    if (!cps) {
        fputs("morrow: out of memory\n", stderr);
        exit(1);
    }
    size_t n = 0;
    size_t pos = 0;
    while (pos < text->len) {
        uint32_t cp = 0;
        int64_t step = m_rt_utf8_decode(text->data, text->len, pos, &cp);
        if (step == 0) {
            cp = (unsigned char)text->data[pos];
            step = 1;
        }
        cps[n++] = cp;
        pos += (size_t)step;
    }
    MBuf out = {0};
    while (n > 0) {
        m_rt_buf_cp(&out, cps[--n]);
    }
    free(cps);
    return m_buf_text(&out);
}

static MStr *m_rt_text_trim_start(MStr *text) {
    size_t pos = 0;
    while (pos < text->len) {
        uint32_t cp = 0;
        int64_t step = m_rt_utf8_decode(text->data, text->len, pos, &cp);
        if (step == 0) break;
        if (!m_rt_is_whitespace(cp)) break;
        pos += (size_t)step;
    }
    return m_text_n(text->data + pos, text->len - pos);
}

static MStr *m_rt_text_trim_end(MStr *text) {
    size_t pos = 0;
    size_t end = 0;
    while (pos < text->len) {
        uint32_t cp = 0;
        int64_t step = m_rt_utf8_decode(text->data, text->len, pos, &cp);
        if (step == 0) {
            pos++;
            end = pos;
            continue;
        }
        pos += (size_t)step;
        if (!m_rt_is_whitespace(cp)) end = pos;
    }
    return m_text_n(text->data, end);
}

static MStr *m_rt_text_repeat(MStr *text, int64_t count) {
    if (count < 0) m_panic(m_text("Text.repeat needs a non-negative count"));
    if (count == 0 || text->len == 0) return m_text("");
    size_t total;
    if ((uint64_t)text->len > (uint64_t)SIZE_MAX / (uint64_t)count) {
        m_panic(m_text("Text.repeat result is too large"));
    }
    total = text->len * (size_t)count;
    char *data = (char *)malloc(total + 1);
    if (!data) {
        fputs("morrow: out of memory\n", stderr);
        exit(1);
    }
    for (int64_t index = 0; index < count; index++) {
        memcpy(data + (size_t)index * text->len, text->data, text->len);
    }
    data[total] = '\0';
    MStr *out = m_text_n(data, total);
    free(data);
    return out;
}

static MStr *m_rt_text_pad(MStr *text, int64_t width, MStr *fill, bool start) {
    int64_t current = m_text_char_len(text);
    if (width <= current || fill->len == 0) return m_text_n(text->data, text->len);
    if (fill->len > SIZE_MAX / 4) m_panic(m_text("Text.pad result is too large"));
    size_t fill_chars = (size_t)m_text_char_len(fill);
    size_t needed = (size_t)(width - current);
    MBuf pad = {0};
    size_t written = 0;
    size_t pos = 0;
    while (written < needed) {
        if (pos >= fill->len) pos = 0;
        uint32_t cp = 0;
        int64_t step = m_rt_utf8_decode(fill->data, fill->len, pos, &cp);
        if (step == 0) step = 1;
        m_buf_push(&pad, fill->data + pos, (size_t)step);
        pos += (size_t)step;
        written++;
    }
    (void)fill_chars;
    MBuf out = {0};
    if (start) {
        m_buf_push(&out, pad.data, pad.len);
        m_buf_push(&out, text->data, text->len);
    } else {
        m_buf_push(&out, text->data, text->len);
        m_buf_push(&out, pad.data, pad.len);
    }
    free(pad.data);
    return m_buf_text(&out);
}

static MStr *m_rt_text_char_at(MStr *text, int64_t index, bool *present) {
    if (index < 0) {
        *present = false;
        return m_text("");
    }
    size_t pos = 0;
    int64_t current = 0;
    while (pos < text->len) {
        uint32_t cp = 0;
        int64_t step = m_rt_utf8_decode(text->data, text->len, pos, &cp);
        if (step == 0) break;
        if (current == index) {
            *present = true;
            return m_text_n(text->data + pos, (size_t)step);
        }
        pos += (size_t)step;
        current++;
    }
    *present = false;
    return m_text("");
}

static int64_t m_rt_text_code_point_at(MStr *text, int64_t index, bool *present) {
    if (index < 0) {
        *present = false;
        return -1;
    }
    size_t pos = 0;
    int64_t current = 0;
    while (pos < text->len) {
        uint32_t cp = 0;
        int64_t step = m_rt_utf8_decode(text->data, text->len, pos, &cp);
        if (step == 0) break;
        if (current == index) {
            *present = true;
            return (int64_t)cp;
        }
        pos += (size_t)step;
        current++;
    }
    *present = false;
    return -1;
}

static MStrList m_rt_text_chars(MStr *text) {
    MStrList list = m_text_list(0, NULL);
    size_t pos = 0;
    while (pos < text->len) {
        uint32_t cp = 0;
        int64_t step = m_rt_utf8_decode(text->data, text->len, pos, &cp);
        if (step == 0) step = 1;
        m_text_list_push_native(&list, m_text_n(text->data + pos, (size_t)step));
        pos += (size_t)step;
    }
    return list;
}

/* Byte count of a Text value. */
static int64_t m_rt_text_byte_len(MStr *text) {
    return (int64_t)text->len;
}

static MStr *m_rt_char_to_text(int64_t codepoint) {
    MBuf out = {0};
    if (codepoint >= 0 && codepoint <= 0x10FFFF && !(codepoint >= 0xD800 && codepoint <= 0xDFFF)) {
        m_rt_buf_cp(&out, (uint32_t)codepoint);
    }
    return m_buf_text(&out);
}

/* ------------------------------------------------------------------------- */
/* Normalization (Latin accent table shared with stdlib_ext.rs)              */
/* ------------------------------------------------------------------------- */

static bool m_rt_nfd_pair(uint32_t cp, uint32_t *base, uint32_t *mark) {
    uint32_t first = 0;
    uint32_t second = 0xFFFFFFFFu;
    switch (cp) {
        case 0x00C0: first = 'A'; second = 0x0300; break;
        case 0x00C1: first = 'A'; second = 0x0301; break;
        case 0x00C2: first = 'A'; second = 0x0302; break;
        case 0x00C3: first = 'A'; second = 0x0303; break;
        case 0x00C4: first = 'A'; second = 0x0308; break;
        case 0x00C5: first = 'A'; second = 0x030A; break;
        case 0x00E0: first = 'a'; second = 0x0300; break;
        case 0x00E1: first = 'a'; second = 0x0301; break;
        case 0x00E2: first = 'a'; second = 0x0302; break;
        case 0x00E3: first = 'a'; second = 0x0303; break;
        case 0x00E4: first = 'a'; second = 0x0308; break;
        case 0x00E5: first = 'a'; second = 0x030A; break;
        case 0x00C8: first = 'E'; second = 0x0300; break;
        case 0x00C9: first = 'E'; second = 0x0301; break;
        case 0x00CA: first = 'E'; second = 0x0302; break;
        case 0x00CB: first = 'E'; second = 0x0308; break;
        case 0x00E8: first = 'e'; second = 0x0300; break;
        case 0x00E9: first = 'e'; second = 0x0301; break;
        case 0x00EA: first = 'e'; second = 0x0302; break;
        case 0x00EB: first = 'e'; second = 0x0308; break;
        case 0x00CC: first = 'I'; second = 0x0300; break;
        case 0x00CD: first = 'I'; second = 0x0301; break;
        case 0x00CE: first = 'I'; second = 0x0302; break;
        case 0x00CF: first = 'I'; second = 0x0308; break;
        case 0x00EC: first = 'i'; second = 0x0300; break;
        case 0x00ED: first = 'i'; second = 0x0301; break;
        case 0x00EE: first = 'i'; second = 0x0302; break;
        case 0x00EF: first = 'i'; second = 0x0308; break;
        case 0x00D2: first = 'O'; second = 0x0300; break;
        case 0x00D3: first = 'O'; second = 0x0301; break;
        case 0x00D4: first = 'O'; second = 0x0302; break;
        case 0x00D5: first = 'O'; second = 0x0303; break;
        case 0x00D6: first = 'O'; second = 0x0308; break;
        case 0x00F2: first = 'o'; second = 0x0300; break;
        case 0x00F3: first = 'o'; second = 0x0301; break;
        case 0x00F4: first = 'o'; second = 0x0302; break;
        case 0x00F5: first = 'o'; second = 0x0303; break;
        case 0x00F6: first = 'o'; second = 0x0308; break;
        case 0x00D9: first = 'U'; second = 0x0300; break;
        case 0x00DA: first = 'U'; second = 0x0301; break;
        case 0x00DB: first = 'U'; second = 0x0302; break;
        case 0x00DC: first = 'U'; second = 0x0308; break;
        case 0x00F9: first = 'u'; second = 0x0300; break;
        case 0x00FA: first = 'u'; second = 0x0301; break;
        case 0x00FB: first = 'u'; second = 0x0302; break;
        case 0x00FC: first = 'u'; second = 0x0308; break;
        case 0x00C7: first = 'C'; second = 0x0327; break;
        case 0x00E7: first = 'c'; second = 0x0327; break;
        case 0x00D1: first = 'N'; second = 0x0303; break;
        case 0x00F1: first = 'n'; second = 0x0303; break;
        case 0x00DD: first = 'Y'; second = 0x0301; break;
        case 0x00FD: first = 'y'; second = 0x0301; break;
        default: break;
    }
    if (first == 0 && second == 0xFFFFFFFFu) {
        *base = cp;
        *mark = 0xFFFFFFFFu;
        return false;
    }
    *base = first;
    *mark = second;
    return true;
}

static uint32_t m_rt_compose_latin(uint32_t base, uint32_t mark) {
    switch (base) {
        case 'A':
            if (mark == 0x0300) return 0x00C0;
            if (mark == 0x0301) return 0x00C1;
            if (mark == 0x0302) return 0x00C2;
            if (mark == 0x0303) return 0x00C3;
            if (mark == 0x0308) return 0x00C4;
            if (mark == 0x030A) return 0x00C5;
            break;
        case 'a':
            if (mark == 0x0300) return 0x00E0;
            if (mark == 0x0301) return 0x00E1;
            if (mark == 0x0302) return 0x00E2;
            if (mark == 0x0303) return 0x00E3;
            if (mark == 0x0308) return 0x00E4;
            if (mark == 0x030A) return 0x00E5;
            break;
        case 'E':
            if (mark == 0x0300) return 0x00C8;
            if (mark == 0x0301) return 0x00C9;
            if (mark == 0x0302) return 0x00CA;
            if (mark == 0x0308) return 0x00CB;
            break;
        case 'e':
            if (mark == 0x0300) return 0x00E8;
            if (mark == 0x0301) return 0x00E9;
            if (mark == 0x0302) return 0x00EA;
            if (mark == 0x0308) return 0x00EB;
            break;
        case 'I':
            if (mark == 0x0300) return 0x00CC;
            if (mark == 0x0301) return 0x00CD;
            if (mark == 0x0302) return 0x00CE;
            if (mark == 0x0308) return 0x00CF;
            break;
        case 'i':
            if (mark == 0x0300) return 0x00EC;
            if (mark == 0x0301) return 0x00ED;
            if (mark == 0x0302) return 0x00EE;
            if (mark == 0x0308) return 0x00EF;
            break;
        case 'O':
            if (mark == 0x0300) return 0x00D2;
            if (mark == 0x0301) return 0x00D3;
            if (mark == 0x0302) return 0x00D4;
            if (mark == 0x0303) return 0x00D5;
            if (mark == 0x0308) return 0x00D6;
            break;
        case 'o':
            if (mark == 0x0300) return 0x00F2;
            if (mark == 0x0301) return 0x00F3;
            if (mark == 0x0302) return 0x00F4;
            if (mark == 0x0303) return 0x00F5;
            if (mark == 0x0308) return 0x00F6;
            break;
        case 'U':
            if (mark == 0x0300) return 0x00D9;
            if (mark == 0x0301) return 0x00DA;
            if (mark == 0x0302) return 0x00DB;
            if (mark == 0x0308) return 0x00DC;
            break;
        case 'u':
            if (mark == 0x0300) return 0x00F9;
            if (mark == 0x0301) return 0x00FA;
            if (mark == 0x0302) return 0x00FB;
            if (mark == 0x0308) return 0x00FC;
            break;
        case 'C':
            if (mark == 0x0327) return 0x00C7;
            break;
        case 'c':
            if (mark == 0x0327) return 0x00E7;
            break;
        case 'N':
            if (mark == 0x0303) return 0x00D1;
            break;
        case 'n':
            if (mark == 0x0303) return 0x00F1;
            break;
        case 'Y':
            if (mark == 0x0301) return 0x00DD;
            break;
        case 'y':
            if (mark == 0x0301) return 0x00FD;
            break;
        default: break;
    }
    return 0;
}

static MStr *m_rt_normalize_nfd(MStr *text) {
    MBuf out = {0};
    size_t pos = 0;
    while (pos < text->len) {
        uint32_t cp = 0;
        int64_t step = m_rt_utf8_decode(text->data, text->len, pos, &cp);
        if (step == 0) {
            m_buf_push(&out, text->data + pos, 1);
            pos++;
            continue;
        }
        uint32_t base = cp;
        uint32_t mark = 0xFFFFFFFFu;
        m_rt_nfd_pair(cp, &base, &mark);
        m_rt_buf_cp(&out, base);
        if (mark != 0xFFFFFFFFu) m_rt_buf_cp(&out, mark);
        pos += (size_t)step;
    }
    return m_buf_text(&out);
}

static MStr *m_rt_normalize_nfc(MStr *text) {
    MStr *decomposed = m_rt_normalize_nfd(text);
    MBuf out = {0};
    bool have_pending = false;
    uint32_t pending = 0;
    size_t pos = 0;
    while (pos < decomposed->len) {
        uint32_t cp = 0;
        int64_t step = m_rt_utf8_decode(decomposed->data, decomposed->len, pos, &cp);
        if (step == 0) {
            m_buf_push(&out, decomposed->data + pos, 1);
            pos++;
            continue;
        }
        if (have_pending) {
            uint32_t composed = m_rt_compose_latin(pending, cp);
            if (composed != 0) {
                m_rt_buf_cp(&out, composed);
                have_pending = false;
                pos += (size_t)step;
                continue;
            }
            m_rt_buf_cp(&out, pending);
        }
        pending = cp;
        have_pending = true;
        pos += (size_t)step;
    }
    if (have_pending) m_rt_buf_cp(&out, pending);
    return m_buf_text(&out);
}

static MStr *m_rt_strip_accents(MStr *text) {
    MStr *decomposed = m_rt_normalize_nfd(text);
    MBuf out = {0};
    size_t pos = 0;
    while (pos < decomposed->len) {
        uint32_t cp = 0;
        int64_t step = m_rt_utf8_decode(decomposed->data, decomposed->len, pos, &cp);
        if (step == 0) {
            m_buf_push(&out, decomposed->data + pos, 1);
            pos++;
            continue;
        }
        if (!(cp >= 0x0300 && cp <= 0x036F)) m_rt_buf_cp(&out, cp);
        pos += (size_t)step;
    }
    return m_buf_text(&out);
}

/* ------------------------------------------------------------------------- */
/* Byte-list helpers                                                         */
/* ------------------------------------------------------------------------- */

static bool m_rt_int_list_valid_bytes(MIntList values, char **out, size_t *out_len) {
    *out = NULL;
    *out_len = 0;
    for (size_t index = 0; index < values.len; index++) {
        int64_t value = values.items[index];
        if (value < 0 || value > 255) {
            m_rt_set_error("byte value out of range at index %zu", index);
            return false;
        }
    }
    char *bytes = (char *)malloc(values.len ? values.len : 1);
    if (!bytes) {
        fputs("morrow: out of memory\n", stderr);
        exit(1);
    }
    for (size_t index = 0; index < values.len; index++) {
        bytes[index] = (char)(unsigned char)values.items[index];
    }
    *out = bytes;
    *out_len = values.len;
    return true;
}

static MIntList m_rt_int_list_from_bytes(const char *bytes, size_t len) {
    MIntList out = m_int_list(0, NULL);
    out.len = len;
    if (len) {
        out.items = (int64_t *)malloc(len * sizeof(int64_t));
        if (!out.items) {
            fputs("morrow: out of memory\n", stderr);
            exit(1);
        }
        for (size_t index = 0; index < len; index++) {
            out.items[index] = (int64_t)(unsigned char)bytes[index];
        }
    }
    return out;
}

/* ------------------------------------------------------------------------- */
/* UTF-8, UTF-16, UTF-32, hex, Base64 and URL codecs                         */
/* ------------------------------------------------------------------------- */

static MIntList m_rt_encode_utf8(MStr *text) {
    return m_rt_int_list_from_bytes(text->data, text->len);
}

static bool m_rt_valid_utf8_bytes(const char *bytes, size_t len, size_t *bad_at) {
    size_t pos = 0;
    while (pos < len) {
        uint32_t cp = 0;
        int64_t step = m_rt_utf8_decode(bytes, len, pos, &cp);
        if (step == 0) {
            if (bad_at) *bad_at = pos;
            return false;
        }
        pos += (size_t)step;
    }
    return true;
}

static MStr *m_rt_decode_utf8(MIntList bytes, bool *ok) {
    m_rt_clear_error();
    char *raw = NULL;
    size_t len = 0;
    if (!m_rt_int_list_valid_bytes(bytes, &raw, &len)) {
        *ok = false;
        return m_text("");
    }
    size_t bad = 0;
    if (!m_rt_valid_utf8_bytes(raw, len, &bad)) {
        free(raw);
        *ok = false;
        m_rt_set_error("invalid UTF-8 at byte %zu", bad);
        return m_text("");
    }
    MStr *out = m_text_n(raw, len);
    free(raw);
    *ok = true;
    return out;
}

static MIntList m_rt_encode_utf16le(MStr *text) {
    MBuf out = {0};
    size_t pos = 0;
    while (pos < text->len) {
        uint32_t cp = 0;
        int64_t step = m_rt_utf8_decode(text->data, text->len, pos, &cp);
        if (step == 0) cp = (unsigned char)text->data[pos];
        pos += (size_t)(step ? step : 1);
        if (cp <= 0xFFFF) {
            char unit[2] = {(char)(cp & 0xFF), (char)((cp >> 8) & 0xFF)};
            m_buf_push(&out, unit, 2);
        } else {
            uint32_t value = cp - 0x10000;
            uint32_t high = 0xD800 + (value >> 10);
            uint32_t low = 0xDC00 + (value & 0x3FF);
            char pair[4] = {(char)(high & 0xFF), (char)((high >> 8) & 0xFF),
                            (char)(low & 0xFF), (char)((low >> 8) & 0xFF)};
            m_buf_push(&out, pair, 4);
        }
    }
    MIntList list = m_rt_int_list_from_bytes(out.data ? out.data : "", out.len);
    free(out.data);
    return list;
}

static MIntList m_rt_encode_utf16be(MStr *text) {
    MBuf out = {0};
    size_t pos = 0;
    while (pos < text->len) {
        uint32_t cp = 0;
        int64_t step = m_rt_utf8_decode(text->data, text->len, pos, &cp);
        if (step == 0) cp = (unsigned char)text->data[pos];
        pos += (size_t)(step ? step : 1);
        if (cp <= 0xFFFF) {
            char unit[2] = {(char)((cp >> 8) & 0xFF), (char)(cp & 0xFF)};
            m_buf_push(&out, unit, 2);
        } else {
            uint32_t value = cp - 0x10000;
            uint32_t high = 0xD800 + (value >> 10);
            uint32_t low = 0xDC00 + (value & 0x3FF);
            char pair[4] = {(char)((high >> 8) & 0xFF), (char)(high & 0xFF),
                            (char)((low >> 8) & 0xFF), (char)(low & 0xFF)};
            m_buf_push(&out, pair, 4);
        }
    }
    MIntList list = m_rt_int_list_from_bytes(out.data ? out.data : "", out.len);
    free(out.data);
    return list;
}

/* std.text.encodeUtf16 writes a little-endian BOM (FF FE) first. */
static MIntList m_rt_encode_utf16_bom(MStr *text) {
    MIntList le = m_rt_encode_utf16le(text);
    MIntList out = m_int_list(0, NULL);
    out.len = le.len + 2;
    out.items = (int64_t *)malloc(out.len * sizeof(int64_t));
    if (!out.items) {
        fputs("morrow: out of memory\n", stderr);
        exit(1);
    }
    out.items[0] = 0xFF;
    out.items[1] = 0xFE;
    if (le.len) memcpy(out.items + 2, le.items, le.len * sizeof(int64_t));
    return out;
}

static MStr *m_rt_decode_utf16_payload(const char *bytes, size_t len, bool big_endian,
                                       bool *ok) {
    if (len % 2 != 0) {
        *ok = false;
        m_rt_set_error("UTF-16 data has an odd number of bytes");
        return m_text("");
    }
    MBuf out = {0};
    size_t index = 0;
    while (index < len) {
        uint16_t unit = big_endian
            ? (uint16_t)(((unsigned char)bytes[index] << 8) | (unsigned char)bytes[index + 1])
            : (uint16_t)(((unsigned char)bytes[index + 1] << 8) | (unsigned char)bytes[index]);
        index += 2;
        uint32_t cp;
        if (unit >= 0xD800 && unit <= 0xDBFF) {
            if (index >= len) {
                *ok = false;
                m_rt_set_error("UTF-16 data contains an unpaired surrogate");
                return m_text("");
            }
            uint16_t low = big_endian
                ? (uint16_t)(((unsigned char)bytes[index] << 8) | (unsigned char)bytes[index + 1])
                : (uint16_t)(((unsigned char)bytes[index + 1] << 8) | (unsigned char)bytes[index]);
            index += 2;
            if (low < 0xDC00 || low > 0xDFFF) {
                *ok = false;
                m_rt_set_error("UTF-16 data contains an unpaired surrogate");
                return m_text("");
            }
            cp = 0x10000 + (((uint32_t)(unit - 0xD800) << 10) | (uint32_t)(low - 0xDC00));
        } else if (unit >= 0xDC00 && unit <= 0xDFFF) {
            *ok = false;
            m_rt_set_error("UTF-16 data contains an unpaired surrogate");
            return m_text("");
        } else {
            cp = unit;
        }
        m_rt_buf_cp(&out, cp);
    }
    *ok = true;
    return m_buf_text(&out);
}

static MStr *m_rt_decode_utf16le(MIntList bytes, bool *ok) {
    m_rt_clear_error();
    char *raw = NULL;
    size_t len = 0;
    if (!m_rt_int_list_valid_bytes(bytes, &raw, &len)) {
        *ok = false;
        return m_text("");
    }
    MStr *out = m_rt_decode_utf16_payload(raw, len, false, ok);
    free(raw);
    return out;
}

static MStr *m_rt_decode_utf16be(MIntList bytes, bool *ok) {
    m_rt_clear_error();
    char *raw = NULL;
    size_t len = 0;
    if (!m_rt_int_list_valid_bytes(bytes, &raw, &len)) {
        *ok = false;
        return m_text("");
    }
    MStr *out = m_rt_decode_utf16_payload(raw, len, true, ok);
    free(raw);
    return out;
}

/* std.text.decodeUtf16 requires a BOM and selects endianness from it. */
static MStr *m_rt_decode_utf16_bom(MIntList bytes, bool *ok) {
    m_rt_clear_error();
    char *raw = NULL;
    size_t len = 0;
    if (!m_rt_int_list_valid_bytes(bytes, &raw, &len)) {
        *ok = false;
        return m_text("");
    }
    if (len < 2) {
        free(raw);
        *ok = false;
        m_rt_set_error("UTF-16 data needs a byte-order mark");
        return m_text("");
    }
    bool big_endian;
    if ((unsigned char)raw[0] == 0xFF && (unsigned char)raw[1] == 0xFE) {
        big_endian = false;
    } else if ((unsigned char)raw[0] == 0xFE && (unsigned char)raw[1] == 0xFF) {
        big_endian = true;
    } else {
        free(raw);
        *ok = false;
        m_rt_set_error("UTF-16 data needs a byte-order mark");
        return m_text("");
    }
    MStr *out = m_rt_decode_utf16_payload(raw + 2, len - 2, big_endian, ok);
    free(raw);
    return out;
}

static MIntList m_rt_encode_utf32(MStr *text, bool little_endian) {
    MBuf out = {0};
    size_t pos = 0;
    while (pos < text->len) {
        uint32_t cp = 0;
        int64_t step = m_rt_utf8_decode(text->data, text->len, pos, &cp);
        if (step == 0) cp = (unsigned char)text->data[pos];
        pos += (size_t)(step ? step : 1);
        char bytes[4];
        if (little_endian) {
            bytes[0] = (char)(cp & 0xFF);
            bytes[1] = (char)((cp >> 8) & 0xFF);
            bytes[2] = (char)((cp >> 16) & 0xFF);
            bytes[3] = (char)((cp >> 24) & 0xFF);
        } else {
            bytes[0] = (char)((cp >> 24) & 0xFF);
            bytes[1] = (char)((cp >> 16) & 0xFF);
            bytes[2] = (char)((cp >> 8) & 0xFF);
            bytes[3] = (char)(cp & 0xFF);
        }
        m_buf_push(&out, bytes, 4);
    }
    MIntList list = m_rt_int_list_from_bytes(out.data ? out.data : "", out.len);
    free(out.data);
    return list;
}

static MIntList m_rt_encode_utf32le(MStr *text) {
    return m_rt_encode_utf32(text, true);
}

static MIntList m_rt_encode_utf32be(MStr *text) {
    return m_rt_encode_utf32(text, false);
}

static MStr *m_rt_decode_utf32(MIntList units, bool little_endian, bool *ok) {
    m_rt_clear_error();
    char *raw = NULL;
    size_t len = 0;
    if (!m_rt_int_list_valid_bytes(units, &raw, &len)) {
        *ok = false;
        return m_text("");
    }
    if (len % 4 != 0) {
        free(raw);
        *ok = false;
        m_rt_set_error("UTF-32 byte count must be a multiple of four");
        return m_text("");
    }
    MBuf out = {0};
    for (size_t index = 0; index < len; index += 4) {
        uint32_t code;
        if (little_endian) {
            code = (uint32_t)(unsigned char)raw[index] |
                   ((uint32_t)(unsigned char)raw[index + 1] << 8) |
                   ((uint32_t)(unsigned char)raw[index + 2] << 16) |
                   ((uint32_t)(unsigned char)raw[index + 3] << 24);
        } else {
            code = ((uint32_t)(unsigned char)raw[index] << 24) |
                   ((uint32_t)(unsigned char)raw[index + 1] << 16) |
                   ((uint32_t)(unsigned char)raw[index + 2] << 8) |
                   (uint32_t)(unsigned char)raw[index + 3];
        }
        if (code > 0x10FFFF || (code >= 0xD800 && code <= 0xDFFF)) {
            free(raw);
            *ok = false;
            m_rt_set_error("invalid UTF-32 code point %u", code);
            return m_text("");
        }
        m_rt_buf_cp(&out, code);
    }
    free(raw);
    *ok = true;
    return m_buf_text(&out);
}

static MStr *m_rt_decode_utf32le(MIntList units, bool *ok) {
    return m_rt_decode_utf32(units, true, ok);
}

static MStr *m_rt_decode_utf32be(MIntList units, bool *ok) {
    return m_rt_decode_utf32(units, false, ok);
}

static MIntList m_rt_code_points(MStr *text) {
    MIntList out = m_int_list(0, NULL);
    size_t capacity = 0;
    size_t pos = 0;
    while (pos < text->len) {
        uint32_t cp = 0;
        int64_t step = m_rt_utf8_decode(text->data, text->len, pos, &cp);
        if (step == 0) {
            cp = (unsigned char)text->data[pos];
            step = 1;
        }
        if (out.len == capacity) {
            capacity = capacity ? capacity * 2 : 8;
            out.items = (int64_t *)realloc(out.items, capacity * sizeof(int64_t));
            if (!out.items) {
                fputs("morrow: out of memory\n", stderr);
                exit(1);
            }
        }
        out.items[out.len++] = (int64_t)cp;
        pos += (size_t)step;
    }
    return out;
}

static MStr *m_rt_from_code_points(MIntList values, bool *ok) {
    m_rt_clear_error();
    MBuf out = {0};
    for (size_t index = 0; index < values.len; index++) {
        int64_t value = values.items[index];
        if (value < 0 || value > 0x10FFFF ||
            (value >= 0xD800 && value <= 0xDFFF)) {
            *ok = false;
            m_rt_set_error("invalid code point %lld at index %zu", (long long)value, index);
            return m_text("");
        }
        m_rt_buf_cp(&out, (uint32_t)value);
    }
    *ok = true;
    return m_buf_text(&out);
}

static MStr *m_rt_encode_hex(MStr *text) {
    static const char digits[] = "0123456789abcdef";
    size_t len = text->len * 2;
    char *data = (char *)malloc(len + 1);
    if (!data) {
        fputs("morrow: out of memory\n", stderr);
        exit(1);
    }
    for (size_t index = 0; index < text->len; index++) {
        unsigned char byte = (unsigned char)text->data[index];
        data[index * 2] = digits[byte >> 4];
        data[index * 2 + 1] = digits[byte & 0x0F];
    }
    data[len] = '\0';
    MStr *out = m_text_n(data, len);
    free(data);
    return out;
}

static int m_rt_hex_value(unsigned char byte) {
    if (byte >= '0' && byte <= '9') return byte - '0';
    if (byte >= 'a' && byte <= 'f') return byte - 'a' + 10;
    if (byte >= 'A' && byte <= 'F') return byte - 'A' + 10;
    return -1;
}

static MIntList m_rt_decode_hex_bytes(MStr *text, bool *ok) {
    m_rt_clear_error();
    if (text->len % 2 != 0) {
        *ok = false;
        m_rt_set_error("hex text must have an even number of digits, found %zu", text->len);
        return m_int_list(0, NULL);
    }
    MIntList out = m_int_list(0, NULL);
    out.len = text->len / 2;
    if (out.len) {
        out.items = (int64_t *)malloc(out.len * sizeof(int64_t));
        if (!out.items) {
            fputs("morrow: out of memory\n", stderr);
            exit(1);
        }
    }
    for (size_t index = 0; index < text->len; index += 2) {
        int high = m_rt_hex_value((unsigned char)text->data[index]);
        int low = m_rt_hex_value((unsigned char)text->data[index + 1]);
        if (high < 0 || low < 0) {
            size_t at = high < 0 ? index : index + 1;
            *ok = false;
            m_rt_set_error("invalid hex digit at position %zu", at);
            return m_int_list(0, NULL);
        }
        out.items[index / 2] = (int64_t)((high << 4) | low);
    }
    *ok = true;
    return out;
}

static MStr *m_rt_decode_hex(MStr *text, bool *ok) {
    MIntList bytes = m_rt_decode_hex_bytes(text, ok);
    if (!*ok) return m_text("");
    char *raw = NULL;
    size_t len = 0;
    bool bytes_ok = true;
    raw = (char *)malloc(bytes.len ? bytes.len : 1);
    if (!raw) {
        fputs("morrow: out of memory\n", stderr);
        exit(1);
    }
    for (size_t index = 0; index < bytes.len; index++) {
        if (bytes.items[index] < 0 || bytes.items[index] > 255) bytes_ok = false;
        raw[index] = (char)(unsigned char)bytes.items[index];
    }
    size_t bad = 0;
    if (!bytes_ok || !m_rt_valid_utf8_bytes(raw, bytes.len, &bad)) {
        free(raw);
        *ok = false;
        m_rt_set_error("hex data is not valid UTF-8");
        return m_text("");
    }
    MStr *out = m_text_n(raw, bytes.len);
    free(raw);
    *ok = true;
    (void)len;
    return out;
}

static MStr *m_rt_encode_hex_bytes(MIntList bytes, bool *ok) {
    m_rt_clear_error();
    char *raw = NULL;
    size_t len = 0;
    if (!m_rt_int_list_valid_bytes(bytes, &raw, &len)) {
        *ok = false;
        return m_text("");
    }
    static const char digits[] = "0123456789abcdef";
    char *data = (char *)malloc(len * 2 + 1);
    if (!data) {
        fputs("morrow: out of memory\n", stderr);
        exit(1);
    }
    for (size_t index = 0; index < len; index++) {
        unsigned char byte = (unsigned char)raw[index];
        data[index * 2] = digits[byte >> 4];
        data[index * 2 + 1] = digits[byte & 0x0F];
    }
    MStr *out = m_text_n(data, len * 2);
    free(data);
    free(raw);
    *ok = true;
    return out;
}

static MStr *m_rt_encode_base64_bytes(MIntList bytes, bool *ok) {
    m_rt_clear_error();
    char *raw = NULL;
    size_t len = 0;
    if (!m_rt_int_list_valid_bytes(bytes, &raw, &len)) {
        *ok = false;
        return m_text("");
    }
    static const char table[] =
        "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    MBuf out = {0};
    for (size_t index = 0; index < len; index += 3) {
        uint32_t first = (unsigned char)raw[index];
        uint32_t second = index + 1 < len ? (unsigned char)raw[index + 1] : 0;
        uint32_t third = index + 2 < len ? (unsigned char)raw[index + 2] : 0;
        uint32_t number = (first << 16) | (second << 8) | third;
        char chunk[4];
        chunk[0] = table[(number >> 18) & 63];
        chunk[1] = table[(number >> 12) & 63];
        chunk[2] = index + 1 < len ? table[(number >> 6) & 63] : '=';
        chunk[3] = index + 2 < len ? table[number & 63] : '=';
        m_buf_push(&out, chunk, 4);
    }
    free(raw);
    *ok = true;
    return m_buf_text(&out);
}

static MStr *m_rt_encode_base64(MStr *text) {
    bool ok = true;
    return m_rt_encode_base64_bytes(m_rt_encode_utf8(text), &ok);
}

static int m_rt_base64_value(unsigned char byte) {
    if (byte >= 'A' && byte <= 'Z') return byte - 'A';
    if (byte >= 'a' && byte <= 'z') return byte - 'a' + 26;
    if (byte >= '0' && byte <= '9') return byte - '0' + 52;
    if (byte == '+') return 62;
    if (byte == '/') return 63;
    return -1;
}

static MIntList m_rt_decode_base64_bytes(MStr *text, bool *ok) {
    m_rt_clear_error();
    if (text->len % 4 != 0) {
        *ok = false;
        m_rt_set_error("base64 text length must be a multiple of 4, found %zu", text->len);
        return m_int_list(0, NULL);
    }
    size_t groups = text->len / 4;
    MIntList out = m_int_list(0, NULL);
    out.items = (int64_t *)malloc((groups ? groups * 3 : 1) * sizeof(int64_t));
    if (!out.items) {
        fputs("morrow: out of memory\n", stderr);
        exit(1);
    }
    for (size_t group = 0; group < groups; group++) {
        const char *chunk = text->data + group * 4;
        bool last = group + 1 == groups;
        size_t padding = 0;
        while (padding < 4 && chunk[3 - padding] == '=') padding++;
        if (padding > 2) {
            free(out.items);
            *ok = false;
            m_rt_set_error("invalid base64 padding at position %zu", group * 4);
            return m_int_list(0, NULL);
        }
        if (padding > 0 && !last) {
            free(out.items);
            *ok = false;
            m_rt_set_error("unexpected base64 padding at position %zu",
                           group * 4 + 4 - padding);
            return m_int_list(0, NULL);
        }
        size_t data_len = 4 - padding;
        int values[4] = {0, 0, 0, 0};
        for (size_t index = 0; index < data_len; index++) {
            int value = m_rt_base64_value((unsigned char)chunk[index]);
            if (value < 0) {
                free(out.items);
                *ok = false;
                m_rt_set_error("invalid base64 character at position %zu",
                               group * 4 + index);
                return m_int_list(0, NULL);
            }
            values[index] = value;
        }
        if (padding == 2) {
            if ((values[1] & 0x0F) != 0) {
                free(out.items);
                *ok = false;
                m_rt_set_error("non-canonical base64 padding at position %zu",
                               group * 4);
                return m_int_list(0, NULL);
            }
            out.items[out.len++] = (values[0] << 2) | (values[1] >> 4);
        } else if (padding == 1) {
            if ((values[2] & 0x03) != 0) {
                free(out.items);
                *ok = false;
                m_rt_set_error("non-canonical base64 padding at position %zu",
                               group * 4);
                return m_int_list(0, NULL);
            }
            out.items[out.len++] = (values[0] << 2) | (values[1] >> 4);
            out.items[out.len++] = (values[1] << 4) | (values[2] >> 2);
        } else {
            out.items[out.len++] = (values[0] << 2) | (values[1] >> 4);
            out.items[out.len++] = (values[1] << 4) | (values[2] >> 2);
            out.items[out.len++] = (values[2] << 6) | values[3];
        }
    }
    *ok = true;
    return out;
}

static MStr *m_rt_decode_base64(MStr *text, bool *ok) {
    MIntList bytes = m_rt_decode_base64_bytes(text, ok);
    if (!*ok) return m_text("");
    char *raw = (char *)malloc(bytes.len ? bytes.len : 1);
    if (!raw) {
        fputs("morrow: out of memory\n", stderr);
        exit(1);
    }
    for (size_t index = 0; index < bytes.len; index++) {
        raw[index] = (char)(unsigned char)bytes.items[index];
    }
    size_t bad = 0;
    if (!m_rt_valid_utf8_bytes(raw, bytes.len, &bad)) {
        free(raw);
        *ok = false;
        m_rt_set_error("base64 data is not valid UTF-8");
        return m_text("");
    }
    MStr *out = m_text_n(raw, bytes.len);
    free(raw);
    *ok = true;
    return out;
}

static MStr *m_rt_url_encode(MStr *text) {
    static const char digits[] = "0123456789ABCDEF";
    MBuf out = {0};
    for (size_t index = 0; index < text->len; index++) {
        unsigned char byte = (unsigned char)text->data[index];
        if ((byte >= 'A' && byte <= 'Z') || (byte >= 'a' && byte <= 'z') ||
            (byte >= '0' && byte <= '9') || byte == '-' || byte == '_' ||
            byte == '.' || byte == '~') {
            m_buf_push(&out, (const char *)&byte, 1);
        } else {
            char escaped[3] = {'%', digits[byte >> 4], digits[byte & 0x0F]};
            m_buf_push(&out, escaped, 3);
        }
    }
    return m_buf_text(&out);
}

static MStr *m_rt_url_decode(MStr *text, bool *ok) {
    m_rt_clear_error();
    MBuf out = {0};
    size_t index = 0;
    while (index < text->len) {
        if (text->data[index] == '%') {
            int high = index + 1 < text->len
                ? m_rt_hex_value((unsigned char)text->data[index + 1]) : -1;
            int low = index + 2 < text->len
                ? m_rt_hex_value((unsigned char)text->data[index + 2]) : -1;
            if (high < 0 || low < 0) {
                *ok = false;
                m_rt_set_error("invalid percent escape at byte %zu", index);
                return m_text("");
            }
            unsigned char byte = (unsigned char)((high << 4) | low);
            m_buf_push(&out, (const char *)&byte, 1);
            index += 3;
        } else {
            m_buf_push(&out, text->data + index, 1);
            index++;
        }
    }
    if (!m_rt_valid_utf8_bytes(out.data ? out.data : "", out.len, NULL)) {
        *ok = false;
        m_rt_set_error("percent-decoded data is not valid UTF-8");
        return m_text("");
    }
    *ok = true;
    return m_buf_text(&out);
}

/* ------------------------------------------------------------------------- */
/* Regex engine: AST and parser                                              */
/* ------------------------------------------------------------------------- */

#define M_RT_RX_BUDGET UINT64_C(5000000)
#define M_RT_RX_MAX_REPEAT 1000
#define M_RT_RX_MAX_PROGRAM 2000000

typedef enum {
    RX_ITEM_CHAR,
    RX_ITEM_RANGE,
    RX_ITEM_DIGIT,
    RX_ITEM_NOT_DIGIT,
    RX_ITEM_WORD,
    RX_ITEM_NOT_WORD,
    RX_ITEM_SPACE,
    RX_ITEM_NOT_SPACE
} RxItemKind;

typedef struct {
    RxItemKind kind;
    uint32_t a;
    uint32_t b;
} RxItem;

typedef struct {
    bool negated;
    RxItem *items;
    size_t len;
    size_t cap;
} RxClass;

static void m_rt_rx_class_push(RxClass *cls, RxItem item) {
    if (cls->len == cls->cap) {
        cls->cap = cls->cap ? cls->cap * 2 : 8;
        cls->items = (RxItem *)realloc(cls->items, cls->cap * sizeof(RxItem));
        if (!cls->items) {
            fputs("morrow: out of memory\n", stderr);
            exit(1);
        }
    }
    cls->items[cls->len++] = item;
}

static RxClass *m_rt_rx_class_new(bool negated) {
    RxClass *cls = (RxClass *)malloc(sizeof(RxClass));
    if (!cls) {
        fputs("morrow: out of memory\n", stderr);
        exit(1);
    }
    cls->negated = negated;
    cls->items = NULL;
    cls->len = 0;
    cls->cap = 0;
    return cls;
}

static RxClass *m_rt_rx_class_clone(const RxClass *src) {
    RxClass *cls = m_rt_rx_class_new(src->negated);
    for (size_t index = 0; index < src->len; index++) {
        m_rt_rx_class_push(cls, src->items[index]);
    }
    return cls;
}

static void m_rt_rx_class_free(RxClass *cls) {
    if (!cls) return;
    free(cls->items);
    free(cls);
}

static bool m_rt_rx_item_matches(RxItem item, uint32_t ch) {
    switch (item.kind) {
        case RX_ITEM_CHAR: return ch == item.a;
        case RX_ITEM_RANGE: return ch >= item.a && ch <= item.b;
        case RX_ITEM_DIGIT: return m_rt_is_digit(ch);
        case RX_ITEM_NOT_DIGIT: return !m_rt_is_digit(ch);
        case RX_ITEM_WORD: return m_rt_is_alphanumeric(ch) || ch == '_';
        case RX_ITEM_NOT_WORD: return !(m_rt_is_alphanumeric(ch) || ch == '_');
        case RX_ITEM_SPACE: return m_rt_is_whitespace(ch);
        case RX_ITEM_NOT_SPACE: return !m_rt_is_whitespace(ch);
    }
    return false;
}

static bool m_rt_rx_class_matches(const RxClass *cls, uint32_t ch) {
    bool hit = false;
    for (size_t index = 0; index < cls->len; index++) {
        if (m_rt_rx_item_matches(cls->items[index], ch)) {
            hit = true;
            break;
        }
    }
    return cls->negated ? !hit : hit;
}

typedef enum {
    RX_NODE_EMPTY,
    RX_NODE_LITERAL,
    RX_NODE_ANY,
    RX_NODE_CLASS,
    RX_NODE_START,
    RX_NODE_END,
    RX_NODE_CONCAT,
    RX_NODE_ALT,
    RX_NODE_GROUP,
    RX_NODE_REPEAT
} RxNodeKind;

typedef struct RxNode RxNode;
struct RxNode {
    RxNodeKind kind;
    uint32_t ch;
    RxClass *class;
    int group; /* 0 for non-capturing */
    bool lazy;
    size_t min;
    size_t max;
    bool has_max;
    RxNode *inner;
    RxNode **children;
    size_t nchildren;
};

static RxNode *m_rt_rx_node(RxNodeKind kind) {
    RxNode *node = (RxNode *)calloc(1, sizeof(RxNode));
    if (!node) {
        fputs("morrow: out of memory\n", stderr);
        exit(1);
    }
    node->kind = kind;
    return node;
}

static void m_rt_rx_node_free(RxNode *node) {
    if (!node) return;
    if (node->class) m_rt_rx_class_free(node->class);
    if (node->inner) m_rt_rx_node_free(node->inner);
    for (size_t index = 0; index < node->nchildren; index++) {
        m_rt_rx_node_free(node->children[index]);
    }
    free(node->children);
    free(node);
}

typedef struct {
    uint32_t *chars;
    size_t len;
    size_t cap;
    size_t pos;
    size_t groups;
    bool ok;
} RxParser;

static bool m_rt_rx_peek(RxParser *ps, uint32_t *out) {
    if (ps->pos >= ps->len) return false;
    *out = ps->chars[ps->pos];
    return true;
}

static bool m_rt_rx_bump(RxParser *ps, uint32_t *out) {
    if (ps->pos >= ps->len) return false;
    *out = ps->chars[ps->pos++];
    return true;
}

static bool m_rt_rx_eat(RxParser *ps, uint32_t ch) {
    uint32_t current;
    if (m_rt_rx_peek(ps, &current) && current == ch) {
        ps->pos++;
        return true;
    }
    return false;
}

static RxNode *m_rt_rx_parse_alt(RxParser *ps);
static RxNode *m_rt_rx_parse_concat(RxParser *ps);

/* Forward declarations for the mutually recursive parser functions. */
static RxNode *m_rt_rx_parse_atom(RxParser *ps);
static bool m_rt_rx_parse_escape(RxParser *ps, bool *is_item, RxItem *item, uint32_t *ch);

static bool m_rt_rx_parse_braces(RxParser *ps, size_t *out_min, bool *out_has_max,
                                 size_t *out_max, bool *out_lazy) {
    size_t start = ps->pos;
    uint32_t ignored;
    m_rt_rx_bump(ps, &ignored); /* { */
    size_t digits_start = ps->pos;
    size_t min = 0;
    uint32_t ch;
    while (m_rt_rx_peek(ps, &ch) && ch >= '0' && ch <= '9') {
        m_rt_rx_bump(ps, &ch);
        if (min > M_RT_RX_MAX_REPEAT + 1) {
            min = M_RT_RX_MAX_REPEAT + 1;
        } else {
            min = min * 10 + (size_t)(ch - '0');
        }
    }
    if (ps->pos == digits_start) {
        ps->ok = false;
        return false;
    }
    bool has_max;
    size_t max = min;
    if (m_rt_rx_eat(ps, '}')) {
        has_max = true;
    } else if (m_rt_rx_eat(ps, ',')) {
        if (m_rt_rx_eat(ps, '}')) {
            has_max = false;
        } else {
            size_t max_start = ps->pos;
            max = 0;
            while (m_rt_rx_peek(ps, &ch) && ch >= '0' && ch <= '9') {
                m_rt_rx_bump(ps, &ch);
                if (max > M_RT_RX_MAX_REPEAT + 1) {
                    max = M_RT_RX_MAX_REPEAT + 1;
                } else {
                    max = max * 10 + (size_t)(ch - '0');
                }
            }
            if (ps->pos == max_start) {
                ps->ok = false;
                return false;
            }
            if (!m_rt_rx_eat(ps, '}')) {
                ps->ok = false;
                return false;
            }
            if (max < min) {
                ps->ok = false;
                return false;
            }
            has_max = true;
        }
    } else {
        ps->ok = false;
        return false;
    }
    if (min > M_RT_RX_MAX_REPEAT || (has_max && max > M_RT_RX_MAX_REPEAT)) {
        ps->ok = false;
        return false;
    }
    bool lazy = m_rt_rx_eat(ps, '?');
    *out_min = min;
    *out_has_max = has_max;
    *out_max = max;
    *out_lazy = lazy;
    (void)start;
    return true;
}

static RxNode *m_rt_rx_parse_repeat_impl(RxParser *ps) {
    RxNode *atom = m_rt_rx_parse_atom(ps);
    if (!ps->ok) return NULL;
    uint32_t ch;
    if (!m_rt_rx_peek(ps, &ch)) return atom;
    size_t min = 0;
    size_t max = 0;
    bool has_max = false;
    bool lazy = false;
    bool repeat = false;
    if (ch == '*') {
        m_rt_rx_bump(ps, &ch);
        min = 0;
        has_max = false;
        lazy = m_rt_rx_eat(ps, '?');
        repeat = true;
    } else if (ch == '+') {
        m_rt_rx_bump(ps, &ch);
        min = 1;
        has_max = false;
        lazy = m_rt_rx_eat(ps, '?');
        repeat = true;
    } else if (ch == '?') {
        m_rt_rx_bump(ps, &ch);
        min = 0;
        has_max = true;
        max = 1;
        lazy = m_rt_rx_eat(ps, '?');
        repeat = true;
    } else if (ch == '{') {
        if (!m_rt_rx_parse_braces(ps, &min, &has_max, &max, &lazy)) {
            m_rt_rx_node_free(atom);
            return NULL;
        }
        repeat = true;
    }
    if (!repeat) return atom;
    uint32_t next;
    if (m_rt_rx_peek(ps, &next) &&
        (next == '*' || next == '+' || next == '?' || next == '{')) {
        m_rt_rx_node_free(atom);
        ps->ok = false;
        return NULL;
    }
    RxNode *node = m_rt_rx_node(RX_NODE_REPEAT);
    node->inner = atom;
    node->min = min;
    node->has_max = has_max;
    node->max = max;
    node->lazy = lazy;
    return node;
}

static RxNode *m_rt_rx_parse_concat(RxParser *ps) {
    RxNode **children = NULL;
    size_t count = 0;
    size_t cap = 0;
    while (ps->ok) {
        uint32_t ch;
        if (!m_rt_rx_peek(ps, &ch)) break;
        if (ch == ')' || ch == '|') break;
        RxNode *node = m_rt_rx_parse_repeat_impl(ps);
        if (!ps->ok || !node) {
            for (size_t index = 0; index < count; index++) {
                m_rt_rx_node_free(children[index]);
            }
            free(children);
            return NULL;
        }
        if (count == cap) {
            cap = cap ? cap * 2 : 4;
            children = (RxNode **)realloc(children, cap * sizeof(RxNode *));
            if (!children) {
                fputs("morrow: out of memory\n", stderr);
                exit(1);
            }
        }
        children[count++] = node;
    }
    if (count == 0) return m_rt_rx_node(RX_NODE_EMPTY);
    if (count == 1) {
        RxNode *only = children[0];
        free(children);
        return only;
    }
    RxNode *node = m_rt_rx_node(RX_NODE_CONCAT);
    node->children = children;
    node->nchildren = count;
    return node;
}

static RxNode *m_rt_rx_parse_alt(RxParser *ps) {
    RxNode *first = m_rt_rx_parse_concat(ps);
    if (!ps->ok) {
        m_rt_rx_node_free(first);
        return NULL;
    }
    if (!m_rt_rx_eat(ps, '|')) return first;
    RxNode *node = m_rt_rx_node(RX_NODE_ALT);
    size_t cap = 4;
    node->children = (RxNode **)malloc(cap * sizeof(RxNode *));
    if (!node->children) {
        fputs("morrow: out of memory\n", stderr);
        exit(1);
    }
    node->children[node->nchildren++] = first;
    while (ps->ok) {
        RxNode *branch = m_rt_rx_parse_concat(ps);
        if (!ps->ok) {
            m_rt_rx_node_free(branch);
            m_rt_rx_node_free(node);
            return NULL;
        }
        if (node->nchildren == cap) {
            cap *= 2;
            node->children = (RxNode **)realloc(node->children, cap * sizeof(RxNode *));
            if (!node->children) {
                fputs("morrow: out of memory\n", stderr);
                exit(1);
            }
        }
        node->children[node->nchildren++] = branch;
        if (!m_rt_rx_eat(ps, '|')) break;
    }
    return node;
}

static bool m_rt_rx_parse_escape(RxParser *ps, bool *is_item, RxItem *item, uint32_t *ch) {
    uint32_t escaped;
    if (!m_rt_rx_bump(ps, &escaped)) {
        ps->ok = false;
        return false;
    }
    *is_item = false;
    switch (escaped) {
        case 'd': *is_item = true; item->kind = RX_ITEM_DIGIT; return true;
        case 'D': *is_item = true; item->kind = RX_ITEM_NOT_DIGIT; return true;
        case 'w': *is_item = true; item->kind = RX_ITEM_WORD; return true;
        case 'W': *is_item = true; item->kind = RX_ITEM_NOT_WORD; return true;
        case 's': *is_item = true; item->kind = RX_ITEM_SPACE; return true;
        case 'S': *is_item = true; item->kind = RX_ITEM_NOT_SPACE; return true;
        case 'n': *ch = '\n'; return true;
        case 'r': *ch = '\r'; return true;
        case 't': *ch = '\t'; return true;
        case '\\': case '.': case '^': case '$': case '*': case '+': case '?':
        case '(': case ')': case '[': case ']': case '{': case '}': case '|':
        case '-':
            *ch = escaped;
            return true;
        default:
            ps->ok = false;
            return false;
    }
}

static RxNode *m_rt_rx_parse_class(RxParser *ps) {
    bool negated = m_rt_rx_eat(ps, '^');
    RxClass *cls = m_rt_rx_class_new(negated);
    bool first = true;
    for (;;) {
        uint32_t ch;
        if (!m_rt_rx_peek(ps, &ch)) {
            ps->ok = false;
            m_rt_rx_class_free(cls);
            return NULL;
        }
        if (ch == ']' && !first) {
            m_rt_rx_bump(ps, &ch);
            break;
        }
        if (ch == ']' && first) {
            m_rt_rx_bump(ps, &ch);
            RxItem item = {RX_ITEM_CHAR, ']', 0};
            m_rt_rx_class_push(cls, item);
            first = false;
            continue;
        }
        first = false;
        uint32_t piece_ch = 0;
        RxItem piece_item;
        bool piece_is_item = false;
        uint32_t current;
        if (!m_rt_rx_bump(ps, &current)) {
            ps->ok = false;
            m_rt_rx_class_free(cls);
            return NULL;
        }
        if (current == '\\') {
            if (!m_rt_rx_parse_escape(ps, &piece_is_item, &piece_item, &piece_ch)) {
                m_rt_rx_class_free(cls);
                return NULL;
            }
        } else {
            piece_ch = current;
        }
        uint32_t next;
        if (m_rt_rx_peek(ps, &next) && next == '-') {
            uint32_t after;
            if (ps->pos + 1 < ps->len) after = ps->chars[ps->pos + 1];
            else after = 0;
            if (after != ']') {
                m_rt_rx_bump(ps, &next); /* - */
                uint32_t end_ch = 0;
                RxItem end_item;
                bool end_is_item = false;
                uint32_t end_current;
                if (!m_rt_rx_bump(ps, &end_current)) {
                    ps->ok = false;
                    m_rt_rx_class_free(cls);
                    return NULL;
                }
                if (end_current == '\\') {
                    if (!m_rt_rx_parse_escape(ps, &end_is_item, &end_item, &end_ch)) {
                        m_rt_rx_class_free(cls);
                        return NULL;
                    }
                } else {
                    end_ch = end_current;
                }
                if (piece_is_item || end_is_item) {
                    ps->ok = false;
                    m_rt_rx_class_free(cls);
                    return NULL;
                }
                if (piece_ch > end_ch) {
                    ps->ok = false;
                    m_rt_rx_class_free(cls);
                    return NULL;
                }
                RxItem range = {RX_ITEM_RANGE, piece_ch, end_ch};
                m_rt_rx_class_push(cls, range);
                continue;
            }
        }
        if (piece_is_item) {
            m_rt_rx_class_push(cls, piece_item);
        } else {
            RxItem literal = {RX_ITEM_CHAR, piece_ch, 0};
            m_rt_rx_class_push(cls, literal);
        }
    }
    RxNode *node = m_rt_rx_node(RX_NODE_CLASS);
    node->class = cls;
    return node;
}

static RxNode *m_rt_rx_parse_atom(RxParser *ps) {
    size_t position = ps->pos;
    uint32_t ch;
    if (!m_rt_rx_bump(ps, &ch)) {
        ps->ok = false;
        return NULL;
    }
    switch (ch) {
        case '(': {
            int index = 0;
            uint32_t peek;
            if (m_rt_rx_peek(ps, &peek) && peek == '?') {
                if (ps->pos + 1 < ps->len && ps->chars[ps->pos + 1] == ':') {
                    ps->pos += 2;
                } else {
                    ps->ok = false;
                    return NULL;
                }
            } else {
                ps->groups++;
                index = (int)ps->groups;
            }
            RxNode *inner = m_rt_rx_parse_alt(ps);
            if (!ps->ok || !inner) {
                m_rt_rx_node_free(inner);
                return NULL;
            }
            uint32_t close;
            if (!m_rt_rx_eat(ps, ')')) {
                (void)close;
                m_rt_rx_node_free(inner);
                ps->ok = false;
                return NULL;
            }
            RxNode *node = m_rt_rx_node(RX_NODE_GROUP);
            node->group = index;
            node->inner = inner;
            return node;
        }
        case '[': {
            (void)position;
            /* parse_class expects the '[' already consumed. */
            return m_rt_rx_parse_class(ps);
        }
        case '.': return m_rt_rx_node(RX_NODE_ANY);
        case '^': return m_rt_rx_node(RX_NODE_START);
        case '$': return m_rt_rx_node(RX_NODE_END);
        case '\\': {
            RxItem item;
            bool is_item = false;
            uint32_t escaped = 0;
            if (!m_rt_rx_parse_escape(ps, &is_item, &item, &escaped)) return NULL;
            if (is_item) {
                RxClass *cls = m_rt_rx_class_new(false);
                m_rt_rx_class_push(cls, item);
                RxNode *node = m_rt_rx_node(RX_NODE_CLASS);
                node->class = cls;
                return node;
            }
            RxNode *node = m_rt_rx_node(RX_NODE_LITERAL);
            node->ch = escaped;
            return node;
        }
        case '*': case '+': case '?': case '{': case ')':
            ps->ok = false;
            return NULL;
        default: {
            RxNode *node = m_rt_rx_node(RX_NODE_LITERAL);
            node->ch = ch;
            return node;
        }
    }
}

/* ------------------------------------------------------------------------- */
/* Regex engine: bytecode compiler                                           */
/* ------------------------------------------------------------------------- */

typedef enum {
    RX_INST_CHAR,
    RX_INST_ANY,
    RX_INST_CLASS,
    RX_INST_START,
    RX_INST_END,
    RX_INST_SAVE,
    RX_INST_SPLIT,
    RX_INST_JMP,
    RX_INST_SETMARK,
    RX_INST_LOOPCHECK,
    RX_INST_MATCH
} RxInstKind;

typedef struct {
    RxInstKind kind;
    uint32_t ch;
    RxClass *class;
    size_t a;
    size_t b;
    size_t c;
} RxInst;

typedef struct {
    RxInst *program;
    size_t len;
    size_t cap;
    size_t marks;
    bool ok;
} RxCompiler;

static size_t m_rt_rx_emit(RxCompiler *cc, RxInst inst) {
    if (!cc->ok) return 0;
    if (cc->len >= M_RT_RX_MAX_PROGRAM) {
        cc->ok = false;
        return 0;
    }
    if (cc->len == cc->cap) {
        cc->cap = cc->cap ? cc->cap * 2 : 32;
        cc->program = (RxInst *)realloc(cc->program, cc->cap * sizeof(RxInst));
        if (!cc->program) {
            fputs("morrow: out of memory\n", stderr);
            exit(1);
        }
    }
    cc->program[cc->len] = inst;
    return cc->len++;
}

static void m_rt_rx_emit_node(RxCompiler *cc, const RxNode *node);

static void m_rt_rx_emit_alt(RxCompiler *cc, RxNode **branches, size_t count) {
    if (count == 0) return;
    if (count == 1) {
        m_rt_rx_emit_node(cc, branches[0]);
        return;
    }
    RxInst split = {RX_INST_SPLIT, 0, NULL, 0, 0, 0};
    size_t at = m_rt_rx_emit(cc, split);
    size_t first = cc->len;
    m_rt_rx_emit_node(cc, branches[0]);
    RxInst jump = {RX_INST_JMP, 0, NULL, 0, 0, 0};
    size_t jump_at = m_rt_rx_emit(cc, jump);
    size_t second = cc->len;
    cc->program[at].a = first;
    cc->program[at].b = second;
    m_rt_rx_emit_alt(cc, branches + 1, count - 1);
    size_t after = cc->len;
    cc->program[jump_at].a = after;
}

static void m_rt_rx_emit_star(RxCompiler *cc, const RxNode *inner, bool lazy) {
    size_t slot = cc->marks++;
    size_t start = cc->len;
    RxInst split = {RX_INST_SPLIT, 0, NULL, 0, 0, 0};
    m_rt_rx_emit(cc, split);
    size_t body = cc->len;
    RxInst mark = {RX_INST_SETMARK, 0, NULL, slot, 0, 0};
    m_rt_rx_emit(cc, mark);
    m_rt_rx_emit_node(cc, inner);
    RxInst check = {RX_INST_LOOPCHECK, 0, NULL, slot, start, 0};
    size_t check_at = m_rt_rx_emit(cc, check);
    size_t after = cc->len;
    cc->program[start].a = lazy ? after : body;
    cc->program[start].b = lazy ? body : after;
    cc->program[check_at].c = after;
}

static void m_rt_rx_emit_optional(RxCompiler *cc, const RxNode *inner, bool lazy) {
    size_t split_at = cc->len;
    RxInst split = {RX_INST_SPLIT, 0, NULL, 0, 0, 0};
    m_rt_rx_emit(cc, split);
    size_t body = cc->len;
    m_rt_rx_emit_node(cc, inner);
    size_t after = cc->len;
    cc->program[split_at].a = lazy ? after : body;
    cc->program[split_at].b = lazy ? body : after;
}

static void m_rt_rx_emit_node(RxCompiler *cc, const RxNode *node) {
    if (!cc->ok || !node) return;
    switch (node->kind) {
        case RX_NODE_EMPTY:
            break;
        case RX_NODE_LITERAL: {
            RxInst inst = {RX_INST_CHAR, node->ch, NULL, 0, 0, 0};
            m_rt_rx_emit(cc, inst);
            break;
        }
        case RX_NODE_ANY: {
            RxInst inst = {RX_INST_ANY, 0, NULL, 0, 0, 0};
            m_rt_rx_emit(cc, inst);
            break;
        }
        case RX_NODE_CLASS: {
            RxInst inst = {RX_INST_CLASS, 0, m_rt_rx_class_clone(node->class), 0, 0, 0};
            m_rt_rx_emit(cc, inst);
            break;
        }
        case RX_NODE_START: {
            RxInst inst = {RX_INST_START, 0, NULL, 0, 0, 0};
            m_rt_rx_emit(cc, inst);
            break;
        }
        case RX_NODE_END: {
            RxInst inst = {RX_INST_END, 0, NULL, 0, 0, 0};
            m_rt_rx_emit(cc, inst);
            break;
        }
        case RX_NODE_CONCAT:
            for (size_t index = 0; index < node->nchildren; index++) {
                m_rt_rx_emit_node(cc, node->children[index]);
            }
            break;
        case RX_NODE_ALT:
            m_rt_rx_emit_alt(cc, node->children, node->nchildren);
            break;
        case RX_NODE_GROUP: {
            if (node->group > 0) {
                RxInst save = {RX_INST_SAVE, 0, NULL, (size_t)node->group * 2, 0, 0};
                m_rt_rx_emit(cc, save);
            }
            m_rt_rx_emit_node(cc, node->inner);
            if (node->group > 0) {
                RxInst save = {RX_INST_SAVE, 0, NULL,
                               (size_t)node->group * 2 + 1, 0, 0};
                m_rt_rx_emit(cc, save);
            }
            break;
        }
        case RX_NODE_REPEAT: {
            for (size_t index = 0; index < node->min && cc->ok; index++) {
                m_rt_rx_emit_node(cc, node->inner);
            }
            if (cc->ok) {
                if (!node->has_max) {
                    m_rt_rx_emit_star(cc, node->inner, node->lazy);
                } else {
                    for (size_t index = node->min; index < node->max && cc->ok; index++) {
                        m_rt_rx_emit_optional(cc, node->inner, node->lazy);
                    }
                }
            }
            break;
        }
    }
}

/* ------------------------------------------------------------------------- */
/* Regex engine: compiled regex and virtual machine                          */
/* ------------------------------------------------------------------------- */

typedef struct MRx {
    RxInst *program;
    size_t program_len;
    size_t group_count;
    size_t mark_count;
    MStr *pattern;
} MRx;

typedef struct {
    size_t start;
    size_t end;
    MStr *text;
    size_t group_count;
    MStr **groups;
} MRxMatch;

static void m_rt_regex_match_free(MRxMatch *match) {
    if (!match) return;
    if (match->groups) {
        for (size_t index = 0; index < match->group_count; index++) {
            /* Groups are owned by the match; NULL marks an unmatched group. */
            free(match->groups[index]);
        }
        free(match->groups);
    }
    free(match->text);
    match->text = NULL;
    match->groups = NULL;
    match->group_count = 0;
    match->start = 0;
    match->end = 0;
}

static void m_rt_regex_free(MRx *regex) {
    if (!regex) return;
    for (size_t index = 0; index < regex->program_len; index++) {
        if (regex->program[index].class) m_rt_rx_class_free(regex->program[index].class);
    }
    free(regex->program);
    free(regex->pattern);
    free(regex);
}

static void m_rt_rx_decode_chars(MStr *text, uint32_t **out_chars, size_t *out_len) {
    size_t count = (size_t)m_text_char_len(text);
    uint32_t *chars = (uint32_t *)malloc((count ? count : 1) * sizeof(uint32_t));
    if (!chars) {
        fputs("morrow: out of memory\n", stderr);
        exit(1);
    }
    size_t n = 0;
    size_t pos = 0;
    while (pos < text->len) {
        uint32_t cp = 0;
        int64_t step = m_rt_utf8_decode(text->data, text->len, pos, &cp);
        if (step == 0) {
            cp = (unsigned char)text->data[pos];
            step = 1;
        }
        if (n < count) chars[n++] = cp;
        pos += (size_t)step;
    }
    *out_chars = chars;
    *out_len = n;
}

static MStr *m_rt_rx_chars_to_text(const uint32_t *chars, size_t start, size_t end) {
    MBuf out = {0};
    for (size_t index = start; index < end; index++) {
        m_rt_buf_cp(&out, chars[index]);
    }
    return m_buf_text(&out);
}

static MRx *m_rt_regex_new(MStr *pattern, bool *ok) {
    m_rt_clear_error();
    uint32_t *chars = NULL;
    size_t len = 0;
    /* Decode the pattern strictly; invalid UTF-8 is an invalid pattern. */
    size_t count = (size_t)m_text_char_len(pattern);
    chars = (uint32_t *)malloc((count ? count : 1) * sizeof(uint32_t));
    if (!chars) {
        fputs("morrow: out of memory\n", stderr);
        exit(1);
    }
    size_t pos = 0;
    while (pos < pattern->len) {
        uint32_t cp = 0;
        int64_t step = m_rt_utf8_decode(pattern->data, pattern->len, pos, &cp);
        if (step == 0) {
            free(chars);
            *ok = false;
            m_rt_set_error("invalid UTF-8 in pattern");
            return NULL;
        }
        chars[len++] = cp;
        pos += (size_t)step;
    }
    RxParser parser;
    memset(&parser, 0, sizeof parser);
    parser.chars = chars;
    parser.len = len;
    parser.ok = true;
    RxNode *root = m_rt_rx_parse_alt(&parser);
    bool parsed = parser.ok && root && parser.pos == parser.len;
    size_t group_count = parser.groups;
    free(chars);
    if (!parsed) {
        m_rt_rx_node_free(root);
        *ok = false;
        m_rt_set_error("invalid regular expression");
        return NULL;
    }
    RxCompiler compiler;
    memset(&compiler, 0, sizeof compiler);
    compiler.ok = true;
    RxInst save0 = {RX_INST_SAVE, 0, NULL, 0, 0, 0};
    m_rt_rx_emit(&compiler, save0);
    m_rt_rx_emit_node(&compiler, root);
    RxInst save1 = {RX_INST_SAVE, 0, NULL, 1, 0, 0};
    m_rt_rx_emit(&compiler, save1);
    RxInst match = {RX_INST_MATCH, 0, NULL, 0, 0, 0};
    m_rt_rx_emit(&compiler, match);
    m_rt_rx_node_free(root);
    if (!compiler.ok) {
        for (size_t index = 0; index < compiler.len; index++) {
            if (compiler.program[index].class) {
                m_rt_rx_class_free(compiler.program[index].class);
            }
        }
        free(compiler.program);
        *ok = false;
        m_rt_set_error("regular expression is too large");
        return NULL;
    }
    MRx *regex = (MRx *)malloc(sizeof(MRx));
    if (!regex) {
        fputs("morrow: out of memory\n", stderr);
        exit(1);
    }
    regex->program = compiler.program;
    regex->program_len = compiler.len;
    regex->group_count = group_count;
    regex->mark_count = compiler.marks;
    regex->pattern = m_text_n(pattern->data, pattern->len);
    *ok = true;
    return regex;
}

static bool m_rt_regex_is_valid(MStr *pattern) {
    bool ok = true;
    MRx *regex = m_rt_regex_new(pattern, &ok);
    if (!ok) return false;
    m_rt_regex_free(regex);
    return true;
}

typedef enum {
    RX_VM_FAILED,
    RX_VM_MATCHED,
    RX_VM_EXHAUSTED
} RxVmOutcome;

typedef struct {
    size_t pc;
    size_t pos;
    size_t *saves;
    size_t *marks;
} RxFrame;

typedef struct {
    RxFrame *items;
    size_t len;
    size_t cap;
} RxStack;

static void m_rt_rx_stack_push(RxStack *stack, RxFrame frame) {
    if (stack->len == stack->cap) {
        stack->cap = stack->cap ? stack->cap * 2 : 16;
        stack->items = (RxFrame *)realloc(stack->items, stack->cap * sizeof(RxFrame));
        if (!stack->items) {
            fputs("morrow: out of memory\n", stderr);
            exit(1);
        }
    }
    stack->items[stack->len++] = frame;
}

static RxVmOutcome m_rt_rx_run_at(const MRx *regex, const uint32_t *chars, size_t len,
                                  size_t start, uint64_t *budget, size_t *out_end,
                                  size_t *out_saves) {
    size_t slots = (regex->group_count + 1) * 2;
    size_t *saves = (size_t *)malloc(slots * sizeof(size_t));
    size_t *marks = (size_t *)malloc((regex->mark_count ? regex->mark_count : 1) * sizeof(size_t));
    if (!saves || !marks) {
        fputs("morrow: out of memory\n", stderr);
        exit(1);
    }
    for (size_t index = 0; index < slots; index++) saves[index] = SIZE_MAX;
    for (size_t index = 0; index < regex->mark_count; index++) marks[index] = SIZE_MAX;
    size_t pc = 0;
    size_t pos = start;
    RxStack stack;
    memset(&stack, 0, sizeof stack);
    RxVmOutcome outcome = RX_VM_FAILED;
    for (;;) {
        if (*budget == 0) {
            outcome = RX_VM_EXHAUSTED;
            break;
        }
        *budget -= 1;
        const RxInst *inst = &regex->program[pc];
        bool step = true;
        switch (inst->kind) {
            case RX_INST_CHAR:
                if (pos < len && chars[pos] == inst->ch) {
                    pos++;
                    pc++;
                } else {
                    step = false;
                }
                break;
            case RX_INST_ANY:
                if (pos < len && chars[pos] != '\n') {
                    pos++;
                    pc++;
                } else {
                    step = false;
                }
                break;
            case RX_INST_CLASS:
                if (pos < len && m_rt_rx_class_matches(inst->class, chars[pos])) {
                    pos++;
                    pc++;
                } else {
                    step = false;
                }
                break;
            case RX_INST_START:
                if (pos == 0) pc++;
                else step = false;
                break;
            case RX_INST_END:
                if (pos == len) pc++;
                else step = false;
                break;
            case RX_INST_SAVE:
                saves[inst->a] = pos;
                pc++;
                break;
            case RX_INST_SPLIT: {
                size_t *copy_saves = (size_t *)malloc(slots * sizeof(size_t));
                size_t mark_slots = regex->mark_count ? regex->mark_count : 1;
                size_t *copy_marks = (size_t *)malloc(mark_slots * sizeof(size_t));
                if (!copy_saves || !copy_marks) {
                    fputs("morrow: out of memory\n", stderr);
                    exit(1);
                }
                memcpy(copy_saves, saves, slots * sizeof(size_t));
                memcpy(copy_marks, marks, mark_slots * sizeof(size_t));
                RxFrame frame = {inst->b, pos, copy_saves, copy_marks};
                m_rt_rx_stack_push(&stack, frame);
                pc = inst->a;
                break;
            }
            case RX_INST_JMP:
                pc = inst->a;
                break;
            case RX_INST_SETMARK:
                marks[inst->a] = pos;
                pc++;
                break;
            case RX_INST_LOOPCHECK:
                if (marks[inst->a] == pos) pc = inst->c;
                else pc = inst->b;
                break;
            case RX_INST_MATCH: {
                *out_end = pos;
                memcpy(out_saves, saves, slots * sizeof(size_t));
                outcome = RX_VM_MATCHED;
                goto done;
            }
        }
        if (!step) {
            if (stack.len == 0) {
                outcome = RX_VM_FAILED;
                goto done;
            }
            RxFrame frame = stack.items[--stack.len];
            free(saves);
            free(marks);
            saves = frame.saves;
            marks = frame.marks;
            pc = frame.pc;
            pos = frame.pos;
        }
    }
done:
    for (size_t index = 0; index < stack.len; index++) {
        free(stack.items[index].saves);
        free(stack.items[index].marks);
    }
    free(stack.items);
    free(saves);
    free(marks);
    return outcome;
}

static bool m_rt_rx_search(const MRx *regex, const uint32_t *chars, size_t len,
                           size_t from, uint64_t *budget, size_t *out_start,
                           size_t *out_end, size_t *out_saves) {
    for (size_t start = from; start <= len; start++) {
        size_t end = 0;
        RxVmOutcome outcome = m_rt_rx_run_at(regex, chars, len, start, budget, &end,
                                             out_saves);
        if (outcome == RX_VM_MATCHED) {
            *out_start = start;
            *out_end = end;
            return true;
        }
        if (outcome == RX_VM_EXHAUSTED) return false;
    }
    return false;
}

static void m_rt_rx_build_match(const MRx *regex, const uint32_t *chars, size_t start,
                                size_t end, const size_t *saves, MRxMatch *out) {
    out->start = start;
    out->end = end;
    out->text = m_rt_rx_chars_to_text(chars, start, end);
    out->group_count = regex->group_count;
    out->groups = NULL;
    if (regex->group_count) {
        out->groups = (MStr **)calloc(regex->group_count, sizeof(MStr *));
        if (!out->groups) {
            fputs("morrow: out of memory\n", stderr);
            exit(1);
        }
        for (size_t index = 1; index <= regex->group_count; index++) {
            size_t a = saves[index * 2];
            size_t b = saves[index * 2 + 1];
            if (a != SIZE_MAX && b != SIZE_MAX) {
                out->groups[index - 1] = m_rt_rx_chars_to_text(chars, a, b);
            }
        }
    }
}

static size_t m_rt_regex_group_count(MRx *regex) {
    return regex->group_count;
}

/* Find the leftmost match at or after character index `from_char`. */
static bool m_rt_regex_find_from(MRx *regex, MStr *text, size_t from_char,
                                 MRxMatch *out) {
    memset(out, 0, sizeof *out);
    uint32_t *chars = NULL;
    size_t len = 0;
    m_rt_rx_decode_chars(text, &chars, &len);
    if (from_char > len) {
        free(chars);
        return false;
    }
    uint64_t budget = M_RT_RX_BUDGET;
    size_t slots = (regex->group_count + 1) * 2;
    size_t *saves = (size_t *)malloc(slots * sizeof(size_t));
    if (!saves) {
        fputs("morrow: out of memory\n", stderr);
        exit(1);
    }
    size_t start = 0;
    size_t end = 0;
    bool found = m_rt_rx_search(regex, chars, len, from_char, &budget, &start, &end, saves);
    if (found) m_rt_rx_build_match(regex, chars, start, end, saves, out);
    free(saves);
    free(chars);
    return found;
}

static bool m_rt_regex_find(MRx *regex, MStr *text, size_t from_char, MRxMatch *out) {
    return m_rt_regex_find_from(regex, text, from_char, out);
}

static bool m_rt_regex_is_match(MRx *regex, MStr *text) {
    MRxMatch match;
    bool found = m_rt_regex_find_from(regex, text, 0, &match);
    if (found) m_rt_regex_match_free(&match);
    return found;
}

static size_t m_rt_regex_collect_matches(MRx *regex, const uint32_t *chars, size_t len,
                                         MRxMatch **out) {
    uint64_t budget = M_RT_RX_BUDGET;
    size_t slots = (regex->group_count + 1) * 2;
    size_t *saves = (size_t *)malloc(slots * sizeof(size_t));
    if (!saves) {
        fputs("morrow: out of memory\n", stderr);
        exit(1);
    }
    MRxMatch *matches = NULL;
    size_t count = 0;
    size_t cap = 0;
    size_t from = 0;
    while (from <= len) {
        size_t start = 0;
        size_t end = 0;
        if (!m_rt_rx_search(regex, chars, len, from, &budget, &start, &end, saves)) break;
        if (count == cap) {
            cap = cap ? cap * 2 : 8;
            matches = (MRxMatch *)realloc(matches, cap * sizeof(MRxMatch));
            if (!matches) {
                fputs("morrow: out of memory\n", stderr);
                exit(1);
            }
        }
        m_rt_rx_build_match(regex, chars, start, end, saves, &matches[count]);
        count++;
        from = end == start ? start + 1 : end;
    }
    free(saves);
    *out = matches;
    return count;
}

static MStrList m_rt_regex_find_all_texts(MRx *regex, MStr *text) {
    uint32_t *chars = NULL;
    size_t len = 0;
    m_rt_rx_decode_chars(text, &chars, &len);
    MRxMatch *matches = NULL;
    size_t count = m_rt_regex_collect_matches(regex, chars, len, &matches);
    MStrList list = m_text_list(0, NULL);
    for (size_t index = 0; index < count; index++) {
        m_text_list_push_native(&list, m_text_n(matches[index].text->data,
                                                matches[index].text->len));
    }
    for (size_t index = 0; index < count; index++) m_rt_regex_match_free(&matches[index]);
    free(matches);
    free(chars);
    return list;
}

static MStr *m_rt_regex_replace_all(MRx *regex, MStr *text, MStr *replacement) {
    uint32_t *chars = NULL;
    size_t len = 0;
    m_rt_rx_decode_chars(text, &chars, &len);
    uint32_t *repl = NULL;
    size_t repl_len = 0;
    m_rt_rx_decode_chars(replacement, &repl, &repl_len);
    MRxMatch *matches = NULL;
    size_t count = m_rt_regex_collect_matches(regex, chars, len, &matches);
    MBuf out = {0};
    size_t copied = 0;
    for (size_t index = 0; index < count; index++) {
        MRxMatch *found = &matches[index];
        if (found->start > copied) {
            for (size_t at = copied; at < found->start; at++) {
                m_rt_buf_cp(&out, chars[at]);
            }
        }
        size_t position = 0;
        while (position < repl_len) {
            if (repl[position] == '$') {
                if (position + 1 < repl_len) {
                    uint32_t next = repl[position + 1];
                    if (next == '$') {
                        m_buf_push(&out, "$", 1);
                        position += 2;
                        continue;
                    }
                    if (next >= '0' && next <= '9') {
                        size_t digit = (size_t)(next - '0');
                        if (digit == 0) {
                            m_buf_push(&out, found->text->data, found->text->len);
                        } else if (digit <= found->group_count &&
                                   found->groups[digit - 1] != NULL) {
                            MStr *group = found->groups[digit - 1];
                            m_buf_push(&out, group->data, group->len);
                        }
                        position += 2;
                        continue;
                    }
                }
            }
            m_rt_buf_cp(&out, repl[position]);
            position++;
        }
        copied = found->end;
    }
    if (copied < len) {
        for (size_t at = copied; at < len; at++) m_rt_buf_cp(&out, chars[at]);
    }
    for (size_t index = 0; index < count; index++) m_rt_regex_match_free(&matches[index]);
    free(matches);
    free(repl);
    free(chars);
    return m_buf_text(&out);
}

static MStrList m_rt_regex_split(MRx *regex, MStr *text) {
    uint32_t *chars = NULL;
    size_t len = 0;
    m_rt_rx_decode_chars(text, &chars, &len);
    MRxMatch *matches = NULL;
    size_t count = m_rt_regex_collect_matches(regex, chars, len, &matches);
    MStrList list = m_text_list(0, NULL);
    size_t copied = 0;
    for (size_t index = 0; index < count; index++) {
        MRxMatch *found = &matches[index];
        if (found->start == found->end) continue;
        m_text_list_push_native(&list, m_rt_rx_chars_to_text(chars, copied, found->start));
        copied = found->end;
    }
    m_text_list_push_native(&list, m_rt_rx_chars_to_text(chars, copied, len));
    for (size_t index = 0; index < count; index++) m_rt_regex_match_free(&matches[index]);
    free(matches);
    free(chars);
    return list;
}

/* Pattern-level convenience wrappers used by std.text.regex* functions. */

static bool m_rt_regex_text_is_valid(MStr *pattern) {
    return m_rt_regex_is_valid(pattern);
}

/* Compile `pattern`; on success run `is_match`. Sets *ok=false and returns
   false on an invalid pattern. */
static bool m_rt_regex_text_is_match(MStr *text, MStr *pattern, bool *ok) {
    MRx *regex = m_rt_regex_new(pattern, ok);
    if (!*ok) return false;
    bool matched = m_rt_regex_is_match(regex, text);
    m_rt_regex_free(regex);
    return matched;
}

/* Compile `pattern` and find the first match. Sets *ok=false for an invalid
   pattern; *found=false when no match exists. */
static bool m_rt_regex_text_find(MStr *text, MStr *pattern, bool *ok, bool *found,
                                 MRxMatch *out) {
    *found = false;
    m_rt_regex_match_free(out);
    MRx *regex = m_rt_regex_new(pattern, ok);
    if (!*ok) return false;
    *found = m_rt_regex_find_from(regex, text, 0, out);
    m_rt_regex_free(regex);
    return *found;
}

static MStrList m_rt_regex_text_find_all(MStr *text, MStr *pattern, bool *ok) {
    MRx *regex = m_rt_regex_new(pattern, ok);
    if (!*ok) return m_text_list(0, NULL);
    MStrList list = m_rt_regex_find_all_texts(regex, text);
    m_rt_regex_free(regex);
    return list;
}

static MStr *m_rt_regex_text_replace(MStr *text, MStr *pattern, MStr *replacement,
                                     bool *ok) {
    MRx *regex = m_rt_regex_new(pattern, ok);
    if (!*ok) return m_text("");
    MStr *out = m_rt_regex_replace_all(regex, text, replacement);
    m_rt_regex_free(regex);
    return out;
}

static MStrList m_rt_regex_text_split(MStr *text, MStr *pattern, bool *ok) {
    MRx *regex = m_rt_regex_new(pattern, ok);
    if (!*ok) return m_text_list(0, NULL);
    MStrList list = m_rt_regex_split(regex, text);
    m_rt_regex_free(regex);
    return list;
}

/* convenience for callers that only need a match's text or start index */
static MStr *m_rt_regex_pattern_text(MRx *regex) {
    return m_text_n(regex->pattern->data, regex->pattern->len);
}
