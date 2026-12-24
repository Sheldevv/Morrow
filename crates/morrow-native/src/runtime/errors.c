/* Typed error values and non-local propagation for the native backend. */
#include <setjmp.h>
#include <errno.h>

typedef struct MRtError MRtError;
typedef struct MRtValue {
    int kind; /* 0 int, 1 float, 2 bool, 3 text, 4 unit enum, 5 error */
    int64_t i;
    double f;
    MStr *s;
    MRtError *e;
} MRtValue;

struct MRtError {
    MStr *type_name;
    MStr *variant_name;
    int tag;
    int count;
    MRtValue *values;
};

static MRtError *m_rt_cur_error = NULL;

typedef struct MRtTryFrame {
    jmp_buf env;
    struct MRtTryFrame *prev;
} MRtTryFrame;

static MRtTryFrame *m_rt_try_top = NULL;

static MRtError *m_rt_error_new(MStr *type_name, MStr *variant_name, int tag, int count) {
    MRtError *error = (MRtError *)calloc(1, sizeof(MRtError));
    if (!error) {
        fputs("morrow: out of memory\n", stderr);
        exit(1);
    }
    error->type_name = type_name;
    error->variant_name = variant_name;
    error->tag = tag;
    error->count = count;
    if (count > 0) {
        error->values = (MRtValue *)calloc((size_t)count, sizeof(MRtValue));
        if (!error->values) {
            fputs("morrow: out of memory\n", stderr);
            exit(1);
        }
    }
    return error;
}

static MStr *m_rt_error_format(MRtError *error);

static MRtError *m_rt_error_text(MStr *message) {
    return m_rt_error_new(m_text("Error"), message, 0, 0);
}

static MStr *m_rt_error_to_text(MRtError *error) {
    if (error == NULL) return m_text("");
    if (m_text_eq(error->type_name, m_text("Error"))) return error->variant_name;
    return m_rt_error_format(error);
}

static MRtValue m_rt_value_int(int64_t value) {
    MRtValue out;
    memset(&out, 0, sizeof(out));
    out.kind = 0;
    out.i = value;
    return out;
}

static MRtValue m_rt_value_float(double value) {
    MRtValue out;
    memset(&out, 0, sizeof(out));
    out.kind = 1;
    out.f = value;
    out.i = (int64_t)value;
    return out;
}

static MRtValue m_rt_value_bool(bool value) {
    MRtValue out;
    memset(&out, 0, sizeof(out));
    out.kind = 2;
    out.i = value ? 1 : 0;
    return out;
}

static MRtValue m_rt_value_text(MStr *value) {
    MRtValue out;
    memset(&out, 0, sizeof(out));
    out.kind = 3;
    out.s = value;
    return out;
}

static MRtValue m_rt_value_enum(int64_t value) {
    MRtValue out;
    memset(&out, 0, sizeof(out));
    out.kind = 4;
    out.i = value;
    return out;
}

static MRtValue m_rt_value_error(MRtError *value) {
    MRtValue out;
    memset(&out, 0, sizeof(out));
    out.kind = 5;
    out.e = value;
    return out;
}

static int64_t m_rt_value_as_int(MRtValue value) {
    return value.kind == 1 ? (int64_t)value.f : value.i;
}

static double m_rt_value_as_float(MRtValue value) {
    return value.kind == 1 ? value.f : (double)value.i;
}

static bool m_rt_value_as_bool(MRtValue value) {
    return value.kind == 1 ? value.f != 0.0 : value.i != 0;
}

static MStr *m_rt_value_as_text(MRtValue value) {
    if (value.kind == 3 && value.s) return value.s;
    if (value.kind == 5 && value.e) return m_rt_error_to_text(value.e);
    if (value.kind == 1) return m_text_of_float(value.f);
    return m_text_of_int(value.i);
}

static MRtError *m_rt_value_as_error(MRtValue value) {
    return value.e;
}

static MStr *m_rt_value_format(MRtValue value) {
    switch (value.kind) {
        case 1: return m_text_of_float(value.f);
        case 2: return m_text_of_bool(value.i != 0);
        case 3: return value.s ? value.s : m_text("");
        case 5: if (value.e) return m_rt_error_format(value.e); return m_text("?");
        default: return m_text_of_int(value.i);
    }
}

static MStr *m_rt_error_format(MRtError *error) {
    if (error == NULL) return m_text("error");
    if (error->count == 0) {
        if (m_text_eq(error->type_name, m_text("Error"))) return error->variant_name;
        return m_concat(error->type_name, m_concat(m_text("."), error->variant_name));
    }
    MStr *out = m_concat(error->variant_name, m_text("("));
    for (int i = 0; i < error->count; i++) {
        if (i > 0) out = m_concat(out, m_text(", "));
        out = m_concat(out, m_rt_value_format(error->values[i]));
    }
    return m_concat(out, m_text(")"));
}

static void m_rt_raise(MRtError *error) {
    m_rt_cur_error = error;
    if (m_rt_try_top != NULL) {
        MRtTryFrame *frame = m_rt_try_top;
        m_rt_try_top = frame->prev;
        longjmp(frame->env, 1);
    }
    MStr *message = m_rt_error_format(error);
    fputs("error: ", stderr);
    if (message && message->data) fputs(message->data, stderr);
    fputc('\n', stderr);
    exit(1);
}
