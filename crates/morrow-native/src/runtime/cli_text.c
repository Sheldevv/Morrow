/* TextBuilder, std.cli rendering and ArgParser/ParsedArgs for the native
 * backend. Included after core.c/text_ext.c/errors.c. All helpers are static
 * and prefixed m_rt_tb_ or m_rt_cli_. */

/* ------------------------------------------------------------------------- */
/* TextBuilder                                                               */
/* ------------------------------------------------------------------------- */

typedef struct MRtTextBuilder {
    MBuf buf;
} MRtTextBuilder;

static MRtTextBuilder *m_rt_tb_new(void) {
    MRtTextBuilder *builder = (MRtTextBuilder *)calloc(1, sizeof(MRtTextBuilder));
    if (!builder) {
        fputs("morrow: out of memory\n", stderr);
        exit(1);
    }
    return builder;
}

static void m_rt_tb_append(MRtTextBuilder *builder, MStr *text) {
    if (!builder || !text) return;
    m_buf_push(&builder->buf, text->data, text->len);
}

static void m_rt_tb_append_line(MRtTextBuilder *builder, MStr *text) {
    m_rt_tb_append(builder, text);
    m_buf_push(&builder->buf, "\n", 1);
}

static void m_rt_tb_append_char(MRtTextBuilder *builder, int64_t codepoint) {
    if (!builder) return;
    char bytes[4];
    size_t len = m_rt_utf8_encode((uint32_t)codepoint, bytes);
    m_buf_push(&builder->buf, bytes, len);
}

static void m_rt_tb_append_int(MRtTextBuilder *builder, int64_t value) {
    if (!builder) return;
    MStr *text = m_text_of_int(value);
    m_buf_push(&builder->buf, text->data, text->len);
}

static void m_rt_tb_append_float(MRtTextBuilder *builder, double value) {
    if (!builder) return;
    MStr *text = m_text_of_float(value);
    m_buf_push(&builder->buf, text->data, text->len);
}

static void m_rt_tb_append_bool(MRtTextBuilder *builder, bool value) {
    if (!builder) return;
    MStr *text = m_text_of_bool(value);
    m_buf_push(&builder->buf, text->data, text->len);
}

static void m_rt_tb_clear(MRtTextBuilder *builder) {
    if (!builder) return;
    builder->buf.len = 0;
}

static int64_t m_rt_tb_len(MRtTextBuilder *builder) {
    if (!builder) return 0;
    int64_t count = 0;
    for (size_t i = 0; i < builder->buf.len; i++) {
        if (((unsigned char)builder->buf.data[i] & 0xC0) != 0x80) count++;
    }
    return count;
}

static bool m_rt_tb_is_empty(MRtTextBuilder *builder) {
    return !builder || builder->buf.len == 0;
}

static MStr *m_rt_tb_build(MRtTextBuilder *builder) {
    if (!builder) return m_text("");
    return m_text_n(builder->buf.data ? builder->buf.data : "", builder->buf.len);
}

static MStr *m_rt_tb_format(MRtTextBuilder *builder) {
    return m_rt_tb_build(builder);
}

static bool m_rt_tb_eq(MRtTextBuilder *left, MRtTextBuilder *right) {
    size_t llen = left ? left->buf.len : 0;
    size_t rlen = right ? right->buf.len : 0;
    if (llen != rlen) return false;
    if (llen == 0) return true;
    return memcmp(left->buf.data, right->buf.data, llen) == 0;
}

/* ------------------------------------------------------------------------- */
/* std.cli text helpers                                                      */
/* ------------------------------------------------------------------------- */

static MStr *m_rt_cli_style(MStr *text, const char *code) {
    if (!text || text->len == 0) return m_text("");
    MBuf out;
    memset(&out, 0, sizeof(out));
    m_buf_push(&out, "\x1b[", 2);
    m_buf_push(&out, code, strlen(code));
    m_buf_push(&out, "m", 1);
    m_buf_push(&out, text->data, text->len);
    m_buf_push(&out, "\x1b[0m", 4);
    MStr *result = m_text_n(out.data, out.len);
    free(out.data);
    return result;
}

static MStr *m_rt_cli_clear_line(void) {
    return m_text("\x1b[2K");
}

static MStr *m_rt_cli_clear_screen(void) {
    return m_text("\x1b[2J\x1b[H");
}

static MStr *m_rt_cli_cursor(int64_t count, char direction) {
    if (count <= 0) return m_text("");
    char buffer[64];
    snprintf(buffer, sizeof(buffer), "\x1b[%" PRId64 "%c", count, direction);
    return m_text(buffer);
}

static MStr *m_rt_cli_cursor_to_column(int64_t column) {
    if (column <= 0) return m_text("");
    char buffer[64];
    snprintf(buffer, sizeof(buffer), "\x1b[%" PRId64 "G", column);
    return m_text(buffer);
}

static MStr *m_rt_cli_spinner(int64_t frame, MStr *label) {
    static const char frames[4] = {'|', '/', '-', '\\'};
    int64_t index = frame % 4;
    if (index < 0) index += 4;
    MBuf out;
    memset(&out, 0, sizeof(out));
    m_buf_push(&out, &frames[index], 1);
    if (label && label->len > 0) {
        m_buf_push(&out, " ", 1);
        m_buf_push(&out, label->data, label->len);
    }
    MStr *result = m_text_n(out.data, out.len);
    free(out.data);
    return result;
}

static MStr *m_rt_cli_progress_bar(MStr *label, int64_t done, int64_t total, int64_t width) {
    if (width < 0) width = 0;
    int64_t shown_done = 0;
    int64_t shown_total = 0;
    int64_t percent = 100;
    if (total > 0) {
        if (done < 0) done = 0;
        if (done > total) done = total;
        shown_done = done;
        shown_total = total;
        long double fraction = (long double)shown_done * 100.0L / (long double)shown_total;
        percent = (int64_t)fraction;
        if (percent < 0) percent = 0;
        if (percent > 100) percent = 100;
    }
    int64_t filled = 0;
    if (width > 0) {
        if (total <= 0) {
            filled = width;
        } else {
            long double fraction = (long double)shown_done * (long double)width /
                                   (long double)shown_total;
            filled = (int64_t)fraction;
            if (filled < 0) filled = 0;
            if (filled > width) filled = width;
        }
    }
    MBuf out;
    memset(&out, 0, sizeof(out));
    if (label && label->len > 0) {
        m_buf_push(&out, label->data, label->len);
        m_buf_push(&out, " ", 1);
    }
    m_buf_push(&out, "[", 1);
    for (int64_t i = 0; i < filled; i++) m_buf_push(&out, "#", 1);
    for (int64_t i = filled; i < width; i++) m_buf_push(&out, "-", 1);
    char tail[128];
    if (shown_total > 0) {
        snprintf(tail, sizeof(tail), "] %" PRId64 "%% (%" PRId64 "/%" PRId64 ")",
                 percent, shown_done, shown_total);
    } else {
        snprintf(tail, sizeof(tail), "] %" PRId64 "%%", percent);
    }
    m_buf_push(&out, tail, strlen(tail));
    MStr *result = m_text_n(out.data, out.len);
    free(out.data);
    return result;
}

/* Streaming table renderer. Column widths are measured in Unicode scalar
 * values; columns are separated by two spaces and trailing spaces are
 * trimmed from each output line. */
typedef struct MRtCliTable {
    MStrList headers;
    MStrList *rows;
    size_t row_count;
    size_t row_cap;
} MRtCliTable;

static MRtCliTable *m_rt_cli_table_new(MStrList headers) {
    MRtCliTable *table = (MRtCliTable *)calloc(1, sizeof(MRtCliTable));
    if (!table) {
        fputs("morrow: out of memory\n", stderr);
        exit(1);
    }
    table->headers = headers;
    return table;
}

static void m_rt_cli_table_row(MRtCliTable *table, MStrList row) {
    if (!table) return;
    if (table->row_count == table->row_cap) {
        size_t cap = table->row_cap ? table->row_cap * 2 : 8;
        table->rows = (MStrList *)realloc(table->rows, cap * sizeof(MStrList));
        if (!table->rows) {
            fputs("morrow: out of memory\n", stderr);
            exit(1);
        }
        table->row_cap = cap;
    }
    table->rows[table->row_count++] = row;
}

static void m_rt_cli_table_row_push(MRtCliTable *table, MStrList row) {
    m_rt_cli_table_row(table, row);
}

static MStr *m_rt_cli_table_finish(MRtCliTable *table) {
    if (!table) return m_text("");
    size_t column_count = table->headers.len;
    for (size_t r = 0; r < table->row_count; r++) {
        if (table->rows[r].len > column_count) column_count = table->rows[r].len;
    }
    if (table->headers.len == 0 && table->row_count == 0) {
        return m_text("");
    }
    size_t *widths = (size_t *)calloc(column_count ? column_count : 1, sizeof(size_t));
    for (size_t c = 0; c < table->headers.len; c++) {
        size_t len = (size_t)m_text_char_len(table->headers.items[c]);
        if (len > widths[c]) widths[c] = len;
    }
    for (size_t r = 0; r < table->row_count; r++) {
        MStrList row = table->rows[r];
        for (size_t c = 0; c < row.len && c < column_count; c++) {
            size_t len = (size_t)m_text_char_len(row.items[c]);
            if (len > widths[c]) widths[c] = len;
        }
    }
    MBuf out;
    memset(&out, 0, sizeof(out));
    for (size_t pass = 0; pass <= table->row_count; pass++) {
        if (pass == 0 && table->headers.len == 0) continue;
        MStrList cells = pass == 0 ? table->headers : table->rows[pass - 1];
        MBuf line;
        memset(&line, 0, sizeof(line));
        for (size_t c = 0; c < column_count; c++) {
            MStr *cell = c < cells.len ? cells.items[c] : m_text("");
            m_buf_push(&line, cell->data, cell->len);
            if (c + 1 < column_count) {
                size_t len = (size_t)m_text_char_len(cell);
                size_t padding = widths[c] > len ? widths[c] - len : 0;
                for (size_t p = 0; p < padding; p++) m_buf_push(&line, " ", 1);
                m_buf_push(&line, "  ", 2);
            }
        }
        size_t trimmed = line.len;
        while (trimmed > 0 && line.data[trimmed - 1] == ' ') trimmed--;
        if (trimmed > 0) m_buf_push(&out, line.data, trimmed);
        m_buf_push(&out, "\n", 1);
        free(line.data);
    }
    free(widths);
    MStr *result = m_text_n(out.data ? out.data : "", out.len);
    free(out.data);
    return result;
}

/* ------------------------------------------------------------------------- */
/* ArgParser and ParsedArgs                                                  */
/* ------------------------------------------------------------------------- */

typedef struct MRtCliFlag {
    MStr *long_name;
    MStr *short_name; /* NULL when absent */
    MStr *help;
} MRtCliFlag;

typedef struct MRtCliOption {
    MStr *long_name;
    MStr *short_name; /* NULL when absent */
    MStr *help;
} MRtCliOption;

typedef struct MRtCliPositional {
    MStr *name;
    MStr *help;
    bool required;
} MRtCliPositional;

typedef struct MRtCliParser MRtCliParser;
struct MRtCliParser {
    MStr *name;
    MStr *description;
    MRtCliFlag *flags;
    size_t flag_count;
    size_t flag_cap;
    MRtCliOption *options;
    size_t option_count;
    size_t option_cap;
    MRtCliPositional *positionals;
    size_t positional_count;
    size_t positional_cap;
    MRtCliParser **subcommands;
    size_t subcommand_count;
    size_t subcommand_cap;
};

typedef struct MRtCliParsed MRtCliParsed;
struct MRtCliParsed {
    MStrList flags;
    MStrList option_names;
    MStrList option_values;
    MStrList positionals;
    MStr *command; /* NULL when absent */
    MRtCliParsed *sub; /* NULL when absent */
    bool help;
};

static MStr *m_rt_cli_dup_text(MStr *text) {
    if (!text) return m_text("");
    return m_text_n(text->data, text->len);
}

static bool m_rt_cli_str_is(MStr *text, const char *literal) {
    if (!text) return false;
    size_t len = strlen(literal);
    return text->len == len && (len == 0 || memcmp(text->data, literal, len) == 0);
}

static bool m_rt_cli_str_eq(MStr *left, MStr *right) {
    if (!left || !right) return false;
    if (left->len != right->len) return false;
    return left->len == 0 || memcmp(left->data, right->data, left->len) == 0;
}

static bool m_rt_cli_str_starts(MStr *text, const char *prefix) {
    if (!text) return false;
    size_t len = strlen(prefix);
    if (text->len < len) return false;
    return len == 0 || memcmp(text->data, prefix, len) == 0;
}

static MStr *m_rt_cli_str_sub(MStr *text, size_t start, size_t end) {
    if (!text || start >= text->len || end <= start) return m_text("");
    if (end > text->len) end = text->len;
    return m_text_n(text->data + start, end - start);
}

static MRtCliParser *m_rt_cli_parser_new(MStr *name, MStr *description) {
    MRtCliParser *parser = (MRtCliParser *)calloc(1, sizeof(MRtCliParser));
    if (!parser) {
        fputs("morrow: out of memory\n", stderr);
        exit(1);
    }
    parser->name = m_rt_cli_dup_text(name);
    parser->description = m_rt_cli_dup_text(description);
    return parser;
}

static MRtCliParser *m_rt_cli_parser_clone(MRtCliParser *source) {
    if (!source) return m_rt_cli_parser_new(m_text(""), m_text(""));
    MRtCliParser *copy = m_rt_cli_parser_new(source->name, source->description);
    for (size_t i = 0; i < source->flag_count; i++) {
        MRtCliFlag *flag = &source->flags[i];
        if (copy->flag_count == copy->flag_cap) {
            copy->flag_cap = copy->flag_cap ? copy->flag_cap * 2 : 8;
            copy->flags = (MRtCliFlag *)realloc(copy->flags, copy->flag_cap * sizeof(MRtCliFlag));
        }
        copy->flags[copy->flag_count].long_name = m_rt_cli_dup_text(flag->long_name);
        copy->flags[copy->flag_count].short_name =
            flag->short_name ? m_rt_cli_dup_text(flag->short_name) : NULL;
        copy->flags[copy->flag_count].help = m_rt_cli_dup_text(flag->help);
        copy->flag_count++;
    }
    for (size_t i = 0; i < source->option_count; i++) {
        MRtCliOption *option = &source->options[i];
        if (copy->option_count == copy->option_cap) {
            copy->option_cap = copy->option_cap ? copy->option_cap * 2 : 8;
            copy->options = (MRtCliOption *)realloc(copy->options, copy->option_cap * sizeof(MRtCliOption));
        }
        copy->options[copy->option_count].long_name = m_rt_cli_dup_text(option->long_name);
        copy->options[copy->option_count].short_name =
            option->short_name ? m_rt_cli_dup_text(option->short_name) : NULL;
        copy->options[copy->option_count].help = m_rt_cli_dup_text(option->help);
        copy->option_count++;
    }
    for (size_t i = 0; i < source->positional_count; i++) {
        MRtCliPositional *pos = &source->positionals[i];
        if (copy->positional_count == copy->positional_cap) {
            copy->positional_cap = copy->positional_cap ? copy->positional_cap * 2 : 8;
            copy->positionals = (MRtCliPositional *)realloc(copy->positionals, copy->positional_cap * sizeof(MRtCliPositional));
        }
        copy->positionals[copy->positional_count].name = m_rt_cli_dup_text(pos->name);
        copy->positionals[copy->positional_count].help = m_rt_cli_dup_text(pos->help);
        copy->positionals[copy->positional_count].required = pos->required;
        copy->positional_count++;
    }
    for (size_t i = 0; i < source->subcommand_count; i++) {
        if (copy->subcommand_count == copy->subcommand_cap) {
            copy->subcommand_cap = copy->subcommand_cap ? copy->subcommand_cap * 2 : 4;
            copy->subcommands = (MRtCliParser **)realloc(copy->subcommands, copy->subcommand_cap * sizeof(MRtCliParser *));
        }
        copy->subcommands[copy->subcommand_count++] = m_rt_cli_parser_clone(source->subcommands[i]);
    }
    return copy;
}

static void m_rt_cli_parser_flag(MRtCliParser *parser, MStr *long_name, MStr *short_name, MStr *help) {
    if (!parser) return;
    if (parser->flag_count == parser->flag_cap) {
        parser->flag_cap = parser->flag_cap ? parser->flag_cap * 2 : 8;
        parser->flags = (MRtCliFlag *)realloc(parser->flags, parser->flag_cap * sizeof(MRtCliFlag));
    }
    MRtCliFlag *flag = &parser->flags[parser->flag_count++];
    flag->long_name = m_rt_cli_dup_text(long_name);
    flag->short_name = (short_name && short_name->len > 0) ? m_rt_cli_dup_text(short_name) : NULL;
    flag->help = m_rt_cli_dup_text(help);
}

static void m_rt_cli_parser_option(MRtCliParser *parser, MStr *long_name, MStr *short_name, MStr *help) {
    if (!parser) return;
    if (parser->option_count == parser->option_cap) {
        parser->option_cap = parser->option_cap ? parser->option_cap * 2 : 8;
        parser->options = (MRtCliOption *)realloc(parser->options, parser->option_cap * sizeof(MRtCliOption));
    }
    MRtCliOption *option = &parser->options[parser->option_count++];
    option->long_name = m_rt_cli_dup_text(long_name);
    option->short_name = (short_name && short_name->len > 0) ? m_rt_cli_dup_text(short_name) : NULL;
    option->help = m_rt_cli_dup_text(help);
}

static void m_rt_cli_parser_positional(MRtCliParser *parser, MStr *name, MStr *help, bool required) {
    if (!parser) return;
    if (parser->positional_count == parser->positional_cap) {
        parser->positional_cap = parser->positional_cap ? parser->positional_cap * 2 : 8;
        parser->positionals = (MRtCliPositional *)realloc(parser->positionals, parser->positional_cap * sizeof(MRtCliPositional));
    }
    MRtCliPositional *pos = &parser->positionals[parser->positional_count++];
    pos->name = m_rt_cli_dup_text(name);
    pos->help = m_rt_cli_dup_text(help);
    pos->required = required;
}

static void m_rt_cli_parser_command(MRtCliParser *parser, MStr *name, MStr *description, MRtCliParser *sub) {
    if (!parser || !sub) return;
    if (parser->subcommand_count == parser->subcommand_cap) {
        parser->subcommand_cap = parser->subcommand_cap ? parser->subcommand_cap * 2 : 4;
        parser->subcommands = (MRtCliParser **)realloc(parser->subcommands, parser->subcommand_cap * sizeof(MRtCliParser *));
    }
    MRtCliParser *copy = m_rt_cli_parser_clone(sub);
    copy->name = m_rt_cli_dup_text(name);
    copy->description = m_rt_cli_dup_text(description);
    parser->subcommands[parser->subcommand_count++] = copy;
}

static bool m_rt_cli_parser_has_long_help(MRtCliParser *parser) {
    for (size_t i = 0; i < parser->flag_count; i++) {
        if (m_rt_cli_str_is(parser->flags[i].long_name, "help")) return true;
    }
    for (size_t i = 0; i < parser->option_count; i++) {
        if (m_rt_cli_str_is(parser->options[i].long_name, "help")) return true;
    }
    return false;
}

static bool m_rt_cli_parser_has_short_help(MRtCliParser *parser) {
    for (size_t i = 0; i < parser->flag_count; i++) {
        if (parser->flags[i].short_name && m_rt_cli_str_is(parser->flags[i].short_name, "h")) return true;
    }
    for (size_t i = 0; i < parser->option_count; i++) {
        if (parser->options[i].short_name && m_rt_cli_str_is(parser->options[i].short_name, "h")) return true;
    }
    return false;
}

static void m_rt_cli_push_spaces(MBuf *out, size_t count) {
    for (size_t i = 0; i < count; i++) m_buf_push(out, " ", 1);
}

static MStr *m_rt_cli_parser_help(MRtCliParser *parser) {
    MBuf out;
    memset(&out, 0, sizeof(out));
    if (parser->description && parser->description->len > 0) {
        m_buf_push(&out, parser->description->data, parser->description->len);
        m_buf_push(&out, "\n\n", 2);
    }
    m_buf_push(&out, "Usage: ", 7);
    m_buf_push(&out, parser->name->data, parser->name->len);
    MBuf tail;
    memset(&tail, 0, sizeof(tail));
    for (size_t i = 0; i < parser->positional_count; i++) {
        if (tail.len > 0) m_buf_push(&tail, " ", 1);
        m_buf_push(&tail, parser->positionals[i].required ? "<" : "[", 1);
        m_buf_push(&tail, parser->positionals[i].name->data, parser->positionals[i].name->len);
        m_buf_push(&tail, parser->positionals[i].required ? ">" : "]", 1);
    }
    if (parser->subcommand_count > 0) {
        if (tail.len > 0) m_buf_push(&tail, " ", 1);
        m_buf_push(&tail, "<command>", 9);
    }
    if (tail.len > 0) {
        m_buf_push(&out, " ", 1);
        m_buf_push(&out, tail.data, tail.len);
    }
    free(tail.data);
    m_buf_push(&out, " [options]\n", 11);
    if (parser->subcommand_count > 0) {
        m_buf_push(&out, "\nCommands:\n", 11);
        size_t width = 0;
        for (size_t i = 0; i < parser->subcommand_count; i++) {
            size_t len = (size_t)m_text_char_len(parser->subcommands[i]->name);
            if (len > width) width = len;
        }
        for (size_t i = 0; i < parser->subcommand_count; i++) {
            MRtCliParser *command = parser->subcommands[i];
            m_buf_push(&out, "  ", 2);
            m_buf_push(&out, command->name->data, command->name->len);
            size_t len = (size_t)m_text_char_len(command->name);
            m_rt_cli_push_spaces(&out, width > len ? width - len : 0);
            if (command->description && command->description->len > 0) {
                m_buf_push(&out, "  ", 2);
                m_buf_push(&out, command->description->data, command->description->len);
            }
            m_buf_push(&out, "\n", 1);
        }
    }
    if (parser->positional_count > 0) {
        m_buf_push(&out, "\nArguments:\n", 12);
        size_t width = 0;
        for (size_t i = 0; i < parser->positional_count; i++) {
            size_t len = (size_t)m_text_char_len(parser->positionals[i].name) + 2;
            if (len > width) width = len;
        }
        for (size_t i = 0; i < parser->positional_count; i++) {
            MRtCliPositional *pos = &parser->positionals[i];
            MBuf label;
            memset(&label, 0, sizeof(label));
            m_buf_push(&label, "<", 1);
            m_buf_push(&label, pos->name->data, pos->name->len);
            m_buf_push(&label, ">", 1);
            m_buf_push(&out, "  ", 2);
            m_buf_push(&out, label.data, label.len);
            size_t len = (size_t)m_text_char_len(pos->name) + 2;
            m_rt_cli_push_spaces(&out, width > len ? width - len : 0);
            free(label.data);
            if (pos->help && pos->help->len > 0) {
                m_buf_push(&out, "  ", 2);
                m_buf_push(&out, pos->help->data, pos->help->len);
            }
            m_buf_push(&out, "\n", 1);
        }
    }
    m_buf_push(&out, "\nOptions:\n", 10);
    MBuf labels;
    MBuf helps;
    memset(&labels, 0, sizeof(labels));
    memset(&helps, 0, sizeof(helps));
    size_t entry_count = 0;
    size_t width = 0;
    bool long_help = m_rt_cli_parser_has_long_help(parser);
    bool short_help = m_rt_cli_parser_has_short_help(parser);
    MBuf entry_labels[1];
    (void)entry_labels;
    /* Build entry list in small dynamic arrays. */
    MStrList label_list;
    MStrList help_list;
    memset(&label_list, 0, sizeof(label_list));
    memset(&help_list, 0, sizeof(help_list));
    if (!long_help && !short_help) {
        m_text_list_push_native(&label_list, m_text("-h, --help"));
        m_text_list_push_native(&help_list, m_text("Show this help"));
    } else if (!short_help) {
        m_text_list_push_native(&label_list, m_text("-h"));
        m_text_list_push_native(&help_list, m_text("Show this help"));
    } else if (!long_help) {
        m_text_list_push_native(&label_list, m_text("    --help"));
        m_text_list_push_native(&help_list, m_text("Show this help"));
    }
    for (size_t i = 0; i < parser->flag_count; i++) {
        MRtCliFlag *flag = &parser->flags[i];
        MBuf label;
        memset(&label, 0, sizeof(label));
        if (flag->short_name) {
            m_buf_push(&label, "-", 1);
            m_buf_push(&label, flag->short_name->data, flag->short_name->len);
            m_buf_push(&label, ", --", 4);
        } else {
            m_buf_push(&label, "    --", 6);
        }
        m_buf_push(&label, flag->long_name->data, flag->long_name->len);
        MStr *label_text = m_text_n(label.data, label.len);
        free(label.data);
        m_text_list_push_native(&label_list, label_text);
        m_text_list_push_native(&help_list, m_rt_cli_dup_text(flag->help));
    }
    for (size_t i = 0; i < parser->option_count; i++) {
        MRtCliOption *option = &parser->options[i];
        MBuf label;
        memset(&label, 0, sizeof(label));
        if (option->short_name) {
            m_buf_push(&label, "-", 1);
            m_buf_push(&label, option->short_name->data, option->short_name->len);
            m_buf_push(&label, ", --", 4);
        } else {
            m_buf_push(&label, "    --", 6);
        }
        m_buf_push(&label, option->long_name->data, option->long_name->len);
        m_buf_push(&label, " <value>", 8);
        MStr *label_text = m_text_n(label.data, label.len);
        free(label.data);
        m_text_list_push_native(&label_list, label_text);
        m_text_list_push_native(&help_list, m_rt_cli_dup_text(option->help));
    }
    entry_count = label_list.len;
    for (size_t i = 0; i < entry_count; i++) {
        size_t len = (size_t)m_text_char_len(label_list.items[i]);
        if (len > width) width = len;
    }
    for (size_t i = 0; i < entry_count; i++) {
        MStr *label = label_list.items[i];
        MStr *help = help_list.items[i];
        m_buf_push(&out, "  ", 2);
        m_buf_push(&out, label->data, label->len);
        size_t len = (size_t)m_text_char_len(label);
        m_rt_cli_push_spaces(&out, width > len ? width - len : 0);
        if (help && help->len > 0) {
            m_buf_push(&out, "  ", 2);
            m_buf_push(&out, help->data, help->len);
        }
        m_buf_push(&out, "\n", 1);
    }
    free(labels.data);
    free(helps.data);
    free(label_list.items);
    free(help_list.items);
    MStr *result = m_text_n(out.data ? out.data : "", out.len);
    free(out.data);
    return result;
}

static MRtCliParsed *m_rt_cli_parsed_new(void) {
    return (MRtCliParsed *)calloc(1, sizeof(MRtCliParsed));
}

static void m_rt_cli_parsed_push_option(MRtCliParsed *parsed, MStr *name, MStr *value) {
    m_text_list_push_native(&parsed->option_names, name);
    m_text_list_push_native(&parsed->option_values, value);
}

static bool m_rt_cli_parse_internal(MRtCliParser *parser, MStrList args,
                                    MRtCliParsed **out, MStr **error) {
    MRtCliParsed *parsed = m_rt_cli_parsed_new();
    if (!parsed) {
        *error = m_text("out of memory");
        return false;
    }
    size_t index = 0;
    bool options_ended = false;
    while (index < args.len) {
        MStr *argument = args.items[index];
        if (!options_ended && m_rt_cli_str_is(argument, "--")) {
            options_ended = true;
            index++;
            continue;
        }
        bool subcommand_start = parsed->positionals.len == 0;
        if (!options_ended && m_rt_cli_str_starts(argument, "--") && argument->len > 2) {
            MStr *body = m_rt_cli_str_sub(argument, 2, argument->len);
            MStr *name = body;
            MStr *inline_value = NULL;
            for (size_t i = 0; i < body->len; i++) {
                if (body->data[i] == '=') {
                    name = m_rt_cli_str_sub(body, 0, i);
                    inline_value = m_rt_cli_str_sub(body, i + 1, body->len);
                    break;
                }
            }
            if (m_rt_cli_str_is(name, "help") && !m_rt_cli_parser_has_long_help(parser)) {
                parsed->help = true;
                *out = parsed;
                return true;
            }
            bool is_flag = false;
            for (size_t i = 0; i < parser->flag_count; i++) {
                if (m_rt_cli_str_eq(parser->flags[i].long_name, name)) {
                    is_flag = true;
                    break;
                }
            }
            if (is_flag) {
                if (inline_value) {
                    MBuf message;
                    memset(&message, 0, sizeof(message));
                    m_buf_push(&message, "flag `--", 8);
                    m_buf_push(&message, name->data, name->len);
                    m_buf_push(&message, "` does not take a value (found `", strlen("` does not take a value (found `"));
                    m_buf_push(&message, inline_value->data, inline_value->len);
                    m_buf_push(&message, "`)", 2);
                    *error = m_text_n(message.data, message.len);
                    free(message.data);
                    return false;
                }
                m_text_list_push_native(&parsed->flags, m_rt_cli_dup_text(name));
                index++;
                continue;
            }
            bool is_option = false;
            for (size_t i = 0; i < parser->option_count; i++) {
                if (m_rt_cli_str_eq(parser->options[i].long_name, name)) {
                    is_option = true;
                    break;
                }
            }
            if (is_option) {
                MStr *value = NULL;
                if (inline_value) {
                    value = inline_value;
                } else {
                    index++;
                    if (index >= args.len) {
                        MBuf message;
                        memset(&message, 0, sizeof(message));
                        m_buf_push(&message, "option `--", 10);
                        m_buf_push(&message, name->data, name->len);
                        m_buf_push(&message, "` needs a value", 15);
                        *error = m_text_n(message.data, message.len);
                        free(message.data);
                        return false;
                    }
                    value = args.items[index];
                }
                m_rt_cli_parsed_push_option(parsed, m_rt_cli_dup_text(name), m_rt_cli_dup_text(value));
                index++;
                continue;
            }
            MBuf message;
            memset(&message, 0, sizeof(message));
            m_buf_push(&message, "unknown option `--", 18);
            m_buf_push(&message, name->data, name->len);
            m_buf_push(&message, "`", 1);
            *error = m_text_n(message.data, message.len);
            free(message.data);
            return false;
        }
        if (!options_ended && m_rt_cli_str_starts(argument, "-") && argument->len > 1) {
            MStr *body = m_rt_cli_str_sub(argument, 1, argument->len);
            if (m_rt_cli_str_is(body, "h") && !m_rt_cli_parser_has_short_help(parser)) {
                parsed->help = true;
                *out = parsed;
                return true;
            }
            bool matched_flag = false;
            for (size_t i = 0; i < parser->flag_count; i++) {
                if (parser->flags[i].short_name && m_rt_cli_str_eq(parser->flags[i].short_name, body)) {
                    m_text_list_push_native(&parsed->flags, m_rt_cli_dup_text(parser->flags[i].long_name));
                    matched_flag = true;
                    break;
                }
            }
            if (matched_flag) {
                index++;
                continue;
            }
            MRtCliOption *matched_option = NULL;
            for (size_t i = 0; i < parser->option_count; i++) {
                if (parser->options[i].short_name && m_rt_cli_str_eq(parser->options[i].short_name, body)) {
                    matched_option = &parser->options[i];
                    break;
                }
            }
            if (matched_option) {
                index++;
                if (index >= args.len) {
                    MBuf message;
                    memset(&message, 0, sizeof(message));
                    m_buf_push(&message, "option `-", 9);
                    m_buf_push(&message, body->data, body->len);
                    m_buf_push(&message, "` needs a value", 15);
                    *error = m_text_n(message.data, message.len);
                    free(message.data);
                    return false;
                }
                m_rt_cli_parsed_push_option(parsed, m_rt_cli_dup_text(matched_option->long_name),
                                            m_rt_cli_dup_text(args.items[index]));
                index++;
                continue;
            }
            MBuf message;
            memset(&message, 0, sizeof(message));
            m_buf_push(&message, "unknown option `-", 17);
            m_buf_push(&message, body->data, body->len);
            m_buf_push(&message, "`", 1);
            *error = m_text_n(message.data, message.len);
            free(message.data);
            return false;
        }
        if (subcommand_start) {
            MRtCliParser *subcommand = NULL;
            for (size_t i = 0; i < parser->subcommand_count; i++) {
                if (m_rt_cli_str_eq(parser->subcommands[i]->name, argument)) {
                    subcommand = parser->subcommands[i];
                    break;
                }
            }
            if (subcommand) {
                MStrList rest;
                memset(&rest, 0, sizeof(rest));
                for (size_t i = index + 1; i < args.len; i++) {
                    m_text_list_push_native(&rest, args.items[i]);
                }
                MRtCliParsed *sub_parsed = NULL;
                MStr *sub_error = NULL;
                if (!m_rt_cli_parse_internal(subcommand, rest, &sub_parsed, &sub_error)) {
                    MBuf message;
                    memset(&message, 0, sizeof(message));
                    m_buf_push(&message, subcommand->name->data, subcommand->name->len);
                    m_buf_push(&message, ": ", 2);
                    if (sub_error) m_buf_push(&message, sub_error->data, sub_error->len);
                    *error = m_text_n(message.data, message.len);
                    free(message.data);
                    free(rest.items);
                    return false;
                }
                free(rest.items);
                parsed->command = m_rt_cli_dup_text(subcommand->name);
                parsed->help = sub_parsed->help;
                parsed->sub = sub_parsed;
                *out = parsed;
                return true;
            }
        }
        if (parsed->positionals.len >= parser->positional_count) {
            MBuf message;
            memset(&message, 0, sizeof(message));
            m_buf_push(&message, "unexpected argument `", 21);
            m_buf_push(&message, argument->data, argument->len);
            m_buf_push(&message, "`", 1);
            if (parser->subcommand_count > 0 && parsed->positionals.len == 0) {
                m_buf_push(&message, "; expected a command: ", 22);
                for (size_t i = 0; i < parser->subcommand_count; i++) {
                    if (i > 0) m_buf_push(&message, ", ", 2);
                    MStr *name = parser->subcommands[i]->name;
                    m_buf_push(&message, name->data, name->len);
                }
            }
            *error = m_text_n(message.data, message.len);
            free(message.data);
            return false;
        }
        m_text_list_push_native(&parsed->positionals, m_rt_cli_dup_text(argument));
        index++;
    }
    for (size_t position = 0; position < parser->positional_count; position++) {
        if (parser->positionals[position].required && position >= parsed->positionals.len) {
            MBuf message;
            memset(&message, 0, sizeof(message));
            m_buf_push(&message, "missing required argument `<", 28);
            MStr *name = parser->positionals[position].name;
            m_buf_push(&message, name->data, name->len);
            m_buf_push(&message, ">`", 2);
            *error = m_text_n(message.data, message.len);
            free(message.data);
            return false;
        }
    }
    *out = parsed;
    return true;
}

static bool m_rt_cli_parser_parse(MRtCliParser *parser, MStrList args,
                                  MRtCliParsed **out, MStr **error) {
    *out = NULL;
    *error = NULL;
    return m_rt_cli_parse_internal(parser, args, out, error);
}

static bool m_rt_cli_parsed_flag(MRtCliParsed *parsed, MStr *name) {
    if (!parsed) return false;
    for (size_t i = 0; i < parsed->flags.len; i++) {
        if (m_rt_cli_str_eq(parsed->flags.items[i], name)) return true;
    }
    return false;
}

static bool m_rt_cli_parsed_option(MRtCliParsed *parsed, MStr *name, MStr **out) {
    if (out) *out = NULL;
    if (!parsed) return false;
    for (size_t i = parsed->option_names.len; i > 0; i--) {
        if (m_rt_cli_str_eq(parsed->option_names.items[i - 1], name)) {
            if (out) *out = parsed->option_values.items[i - 1];
            return true;
        }
    }
    return false;
}

static MStr *m_rt_cli_parsed_option_or(MRtCliParsed *parsed, MStr *name, MStr *fallback) {
    MStr *value = NULL;
    if (m_rt_cli_parsed_option(parsed, name, &value)) return value;
    return fallback;
}

static MStrList m_rt_cli_parsed_option_all(MRtCliParsed *parsed, MStr *name) {
    MStrList out;
    memset(&out, 0, sizeof(out));
    if (!parsed) return out;
    for (size_t i = 0; i < parsed->option_names.len; i++) {
        if (m_rt_cli_str_eq(parsed->option_names.items[i], name)) {
            m_text_list_push_native(&out, parsed->option_values.items[i]);
        }
    }
    return out;
}

static bool m_rt_cli_parsed_positional(MRtCliParsed *parsed, int64_t index, MStr **out) {
    if (out) *out = NULL;
    if (!parsed || index < 0) return false;
    if ((uint64_t)index >= (uint64_t)parsed->positionals.len) return false;
    if (out) *out = parsed->positionals.items[index];
    return true;
}

static MStrList m_rt_cli_parsed_positionals(MRtCliParsed *parsed) {
    if (!parsed) {
        MStrList empty;
        memset(&empty, 0, sizeof(empty));
        return empty;
    }
    return parsed->positionals;
}

static bool m_rt_cli_parsed_command(MRtCliParsed *parsed, MStr **out) {
    if (out) *out = NULL;
    if (!parsed || !parsed->command) return false;
    if (out) *out = parsed->command;
    return true;
}

static MRtCliParsed *m_rt_cli_parsed_command_args(MRtCliParsed *parsed) {
    if (!parsed) return NULL;
    return parsed->sub;
}

static bool m_rt_cli_parsed_help(MRtCliParsed *parsed) {
    return parsed && parsed->help;
}

static MStr *m_rt_cli_parser_format(MRtCliParser *parser) {
    if (!parser) return m_text("<ArgParser ?>");
    MBuf out;
    memset(&out, 0, sizeof(out));
    m_buf_push(&out, "<ArgParser ", 11);
    m_buf_push(&out, parser->name->data, parser->name->len);
    m_buf_push(&out, ">", 1);
    MStr *result = m_text_n(out.data, out.len);
    free(out.data);
    return result;
}

static MStr *m_rt_cli_parsed_format(MRtCliParsed *parsed) {
    MBuf out;
    memset(&out, 0, sizeof(out));
    m_buf_push(&out, "ParsedArgs[", 11);
    bool first = true;
    if (parsed && parsed->command) {
        m_buf_push(&out, parsed->command->data, parsed->command->len);
        first = false;
    }
    if (parsed) {
        for (size_t i = 0; i < parsed->flags.len; i++) {
            if (!first) m_buf_push(&out, " ", 1);
            m_buf_push(&out, "--", 2);
            m_buf_push(&out, parsed->flags.items[i]->data, parsed->flags.items[i]->len);
            first = false;
        }
        for (size_t i = 0; i < parsed->option_names.len; i++) {
            if (!first) m_buf_push(&out, " ", 1);
            m_buf_push(&out, "--", 2);
            m_buf_push(&out, parsed->option_names.items[i]->data, parsed->option_names.items[i]->len);
            m_buf_push(&out, "=", 1);
            m_buf_push(&out, parsed->option_values.items[i]->data, parsed->option_values.items[i]->len);
            first = false;
        }
        for (size_t i = 0; i < parsed->positionals.len; i++) {
            if (!first) m_buf_push(&out, " ", 1);
            m_buf_push(&out, parsed->positionals.items[i]->data, parsed->positionals.items[i]->len);
            first = false;
        }
    }
    m_buf_push(&out, "]", 1);
    MStr *result = m_text_n(out.data ? out.data : "", out.len);
    free(out.data);
    return result;
}

static bool m_rt_cli_parsed_eq(MRtCliParsed *left, MRtCliParsed *right) {
    if (left == right) return true;
    if (!left || !right) return false;
    if (left->help != right->help || left->flags.len != right->flags.len ||
        left->positionals.len != right->positionals.len ||
        left->option_names.len != right->option_names.len) return false;
    for (size_t i = 0; i < left->flags.len; i++) {
        if (!m_rt_cli_str_eq(left->flags.items[i], right->flags.items[i])) return false;
    }
    for (size_t i = 0; i < left->option_names.len; i++) {
        if (!m_rt_cli_str_eq(left->option_names.items[i], right->option_names.items[i])) return false;
        if (!m_rt_cli_str_eq(left->option_values.items[i], right->option_values.items[i])) return false;
    }
    for (size_t i = 0; i < left->positionals.len; i++) {
        if (!m_rt_cli_str_eq(left->positionals.items[i], right->positionals.items[i])) return false;
    }
    if ((left->command == NULL) != (right->command == NULL)) return false;
    if (left->command && !m_rt_cli_str_eq(left->command, right->command)) return false;
    return m_rt_cli_parsed_eq(left->sub, right->sub);
}
