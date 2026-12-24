/* Morrow native runtime: extended stdlib services.
 * Included after core.c and json_data.c. All helpers are static and prefixed
 * m_rt_ext_. Semantics mirror the interpreter (stdlib_ext.rs, gui_impl.rs,
 * media_impl.rs, db_impl.rs). */

/* ------------------------------------------------------------------------ */
/* std.concurrent                                                           */
/* ------------------------------------------------------------------------ */

extern int strcasecmp(const char *left, const char *right);

typedef struct MRtAtomic {
    int64_t value;
} MRtAtomic;

static MRtAtomic *m_rt_ext_atomic_new(int64_t initial) {
    MRtAtomic *atomic = (MRtAtomic *)m_rt_data_alloc(sizeof(MRtAtomic));
    atomic->value = initial;
    return atomic;
}

static int64_t m_rt_ext_atomic_load(MRtAtomic *atomic) {
    return atomic->value;
}

static void m_rt_ext_atomic_store(MRtAtomic *atomic, int64_t value) {
    atomic->value = value;
}

static int64_t m_rt_ext_atomic_add(MRtAtomic *atomic, int64_t delta) {
    if (delta > 0 && atomic->value > INT64_MAX - delta) {
        atomic->value = INT64_MAX;
    } else if (delta < 0 && atomic->value < INT64_MIN - delta) {
        atomic->value = INT64_MIN;
    } else {
        atomic->value += delta;
    }
    return atomic->value;
}

static int64_t m_rt_ext_atomic_fetch_add(MRtAtomic *atomic, int64_t delta) {
    int64_t old = atomic->value;
    m_rt_ext_atomic_add(atomic, delta);
    return old;
}

static int64_t m_rt_ext_atomic_exchange(MRtAtomic *atomic, int64_t value) {
    int64_t old = atomic->value;
    atomic->value = value;
    return old;
}

static bool m_rt_ext_atomic_compare_exchange(MRtAtomic *atomic, int64_t expected, int64_t value) {
    if (atomic->value != expected) return false;
    atomic->value = value;
    return true;
}

static int64_t m_rt_ext_worker_count(void) {
    return 1;
}

typedef struct MRtClosureQueue {
    MClosure *items;
    size_t len;
    size_t head;
    size_t cap;
} MRtClosureQueue;

static MRtClosureQueue *m_rt_ext_task_queue_new(void) {
    MRtClosureQueue *queue = (MRtClosureQueue *)m_rt_data_alloc(sizeof(MRtClosureQueue));
    memset(queue, 0, sizeof(*queue));
    return queue;
}

static void m_rt_ext_task_queue_push(MRtClosureQueue *queue, MClosure closure) {
    if (queue->len == queue->cap) {
        size_t cap = queue->cap ? queue->cap * 2 : 8;
        queue->items = (MClosure *)m_rt_data_realloc(queue->items, cap * sizeof(MClosure));
        queue->cap = cap;
    }
    queue->items[queue->len++] = closure;
}

static int64_t m_rt_ext_task_queue_len(MRtClosureQueue *queue) {
    return (int64_t)(queue->len - queue->head);
}

static bool m_rt_ext_task_queue_is_empty(MRtClosureQueue *queue) {
    return queue->head >= queue->len;
}

static void m_rt_ext_task_queue_clear(MRtClosureQueue *queue) {
    queue->head = 0;
    queue->len = 0;
}

static bool m_rt_ext_task_queue_run_next(MRtClosureQueue *queue) {
    if (queue->head >= queue->len) return false;
    MClosure closure = queue->items[queue->head++];
    if (closure.invoke) {
        ((void (*)(void *))closure.invoke)(closure.env);
    }
    if (queue->head == queue->len) {
        queue->head = 0;
        queue->len = 0;
    }
    return true;
}

static int64_t m_rt_ext_task_queue_run_all(MRtClosureQueue *queue) {
    int64_t ran = 0;
    while (m_rt_ext_task_queue_run_next(queue)) ran++;
    return ran;
}

typedef struct MRtIntChannel {
    int64_t *items;
    size_t len;
    size_t head;
    size_t cap;
    bool closed;
} MRtIntChannel;

static MRtIntChannel *m_rt_ext_channel_i64_new(void) {
    MRtIntChannel *channel = (MRtIntChannel *)m_rt_data_alloc(sizeof(MRtIntChannel));
    memset(channel, 0, sizeof(*channel));
    return channel;
}

static bool m_rt_ext_channel_i64_send(MRtIntChannel *channel, int64_t value) {
    if (channel->closed) return false;
    if (channel->len == channel->cap) {
        size_t cap = channel->cap ? channel->cap * 2 : 8;
        channel->items = (int64_t *)m_rt_data_realloc(channel->items, cap * sizeof(int64_t));
        channel->cap = cap;
    }
    channel->items[channel->len++] = value;
    return true;
}

static bool m_rt_ext_channel_i64_recv(MRtIntChannel *channel, int64_t *out) {
    if (channel->head >= channel->len) return false;
    *out = channel->items[channel->head++];
    if (channel->head == channel->len) {
        channel->head = 0;
        channel->len = 0;
    }
    return true;
}

static int64_t m_rt_ext_channel_i64_len(MRtIntChannel *channel) {
    return (int64_t)(channel->len - channel->head);
}

static bool m_rt_ext_channel_i64_is_empty(MRtIntChannel *channel) {
    return channel->head >= channel->len;
}

static void m_rt_ext_channel_i64_close(MRtIntChannel *channel) {
    channel->closed = true;
}

static bool m_rt_ext_channel_i64_is_closed(MRtIntChannel *channel) {
    return channel->closed;
}

typedef struct MRtIntMutex {
    int64_t value;
} MRtIntMutex;

static MRtIntMutex *m_rt_ext_mutex_i64_new(int64_t initial) {
    MRtIntMutex *mutex = (MRtIntMutex *)m_rt_data_alloc(sizeof(MRtIntMutex));
    mutex->value = initial;
    return mutex;
}

static int64_t m_rt_ext_mutex_i64_get(MRtIntMutex *mutex) {
    return mutex->value;
}

static void m_rt_ext_mutex_i64_set(MRtIntMutex *mutex, int64_t value) {
    mutex->value = value;
}

static int64_t m_rt_ext_mutex_i64_replace(MRtIntMutex *mutex, int64_t value) {
    int64_t old = mutex->value;
    mutex->value = value;
    return old;
}

/* Applies `fn(env, value)` and stores the returned value in the mutex. */
static int64_t m_rt_ext_mutex_i64_update(MRtIntMutex *mutex, MClosure closure) {
    int64_t (*fn)(void *, int64_t) = (int64_t (*)(void *, int64_t))closure.invoke;
    mutex->value = fn(closure.env, mutex->value);
    return mutex->value;
}

typedef int64_t (*MRtIntClosureFn)(void *, int64_t);

static MIntList m_rt_ext_parallel_map_i64(MIntList input, MClosure closure) {
    MIntList out;
    out.len = input.len;
    out.items = input.len ? (int64_t *)m_rt_data_alloc(input.len * sizeof(int64_t)) : NULL;
    MRtIntClosureFn fn = (MRtIntClosureFn)closure.invoke;
    for (size_t i = 0; i < input.len; i++) {
        out.items[i] = fn(closure.env, input.items[i]);
    }
    return out;
}

/* ------------------------------------------------------------------------ */
/* JSON object helpers shared by gui and db                                 */
/* ------------------------------------------------------------------------ */

typedef struct MRtJObjBuilder {
    MStr **keys;
    MJson **values;
    size_t len;
    size_t cap;
} MRtJObjBuilder;

static void m_rt_ext_jobj_init(MRtJObjBuilder *builder) {
    memset(builder, 0, sizeof(*builder));
}

static void m_rt_ext_jobj_push(MRtJObjBuilder *builder, const char *key, MJson *value) {
    if (builder->len == builder->cap) {
        size_t cap = builder->cap ? builder->cap * 2 : 8;
        builder->keys = (MStr **)m_rt_data_realloc(builder->keys, cap * sizeof(MStr *));
        builder->values = (MJson **)m_rt_data_realloc(builder->values, cap * sizeof(MJson *));
        builder->cap = cap;
    }
    builder->keys[builder->len] = m_text(key);
    builder->values[builder->len] = value ? value : m_rt_json_null();
    builder->len++;
}

static MJson *m_rt_ext_jobj_build(MRtJObjBuilder *builder) {
    return m_rt_json_object(builder->len, builder->keys, builder->values);
}

static MJson *m_rt_ext_json_copy(MJson *json) {
    if (!json) return m_rt_json_null();
    switch (json->kind) {
        case M_JSON_NULL: return m_rt_json_null();
        case M_JSON_BOOL: return m_rt_json_bool(json->boolean);
        case M_JSON_NUMBER: return m_rt_json_number_lexeme(json->number->data, json->number->len);
        case M_JSON_TEXT: return m_rt_json_text(json->text);
        case M_JSON_ARRAY: {
            size_t len = json->array.len;
            MJson **items = len ? (MJson **)m_rt_data_alloc(len * sizeof(MJson *)) : NULL;
            for (size_t i = 0; i < len; i++) items[i] = m_rt_ext_json_copy(json->array.items[i]);
            MJson *out = m_rt_json_array(len, items);
            return out;
        }
        case M_JSON_OBJECT: {
            size_t len = json->object.len;
            MStr **keys = len ? (MStr **)m_rt_data_alloc(len * sizeof(MStr *)) : NULL;
            MJson **values = len ? (MJson **)m_rt_data_alloc(len * sizeof(MJson *)) : NULL;
            for (size_t i = 0; i < len; i++) {
                keys[i] = json->object.keys[i];
                values[i] = m_rt_ext_json_copy(json->object.values[i]);
            }
            return m_rt_json_object(len, keys, values);
        }
    }
    return m_rt_json_null();
}

static MJson *m_rt_ext_json_obj_get_c(MJson *json, const char *key) {
    return m_rt_json_get_key(json, m_text(key));
}

static const char *m_rt_ext_json_text_c(MJson *json, const char *key) {
    MStr *text = NULL;
    MJson *value = m_rt_ext_json_obj_get_c(json, key);
    if (value && m_rt_json_get_text_value(value, &text)) return text->data;
    return "";
}

static bool m_rt_ext_json_i64_c(MJson *json, const char *key, int64_t *out) {
    return m_rt_json_get_int_value(m_rt_ext_json_obj_get_c(json, key), out);
}

static MJson *m_rt_ext_json_obj_set(MJson *node, const char *key, MJson *value) {
    if (!node || node->kind != M_JSON_OBJECT) return node;
    MJson *copy = m_rt_ext_json_copy(node);
    MStr *key_text = m_text(key);
    for (size_t i = 0; i < copy->object.len; i++) {
        if (m_text_eq(copy->object.keys[i], key_text)) {
            copy->object.values[i] = value;
            return copy;
        }
    }
    size_t len = copy->object.len + 1;
    MStr **keys = (MStr **)m_rt_data_alloc(len * sizeof(MStr *));
    MJson **values = (MJson **)m_rt_data_alloc(len * sizeof(MJson *));
    for (size_t i = 0; i + 1 < len; i++) {
        keys[i] = copy->object.keys[i];
        values[i] = copy->object.values[i];
    }
    keys[len - 1] = key_text;
    values[len - 1] = value;
    return m_rt_json_object(len, keys, values);
}

/* ------------------------------------------------------------------------ */
/* std.gui                                                                  */
/* ------------------------------------------------------------------------ */

static MJson *m_rt_ext_gui_label(MStr *text) {
    MRtJObjBuilder b;
    m_rt_ext_jobj_init(&b);
    m_rt_ext_jobj_push(&b, "kind", m_rt_json_text(m_text("label")));
    m_rt_ext_jobj_push(&b, "text", m_rt_json_text(text));
    return m_rt_ext_jobj_build(&b);
}

static MJson *m_rt_ext_gui_button(MStr *id, MStr *text) {
    MRtJObjBuilder b;
    m_rt_ext_jobj_init(&b);
    m_rt_ext_jobj_push(&b, "kind", m_rt_json_text(m_text("button")));
    m_rt_ext_jobj_push(&b, "id", m_rt_json_text(id));
    m_rt_ext_jobj_push(&b, "text", m_rt_json_text(text));
    return m_rt_ext_jobj_build(&b);
}

static MJson *m_rt_ext_gui_text_field(MStr *id, MStr *value) {
    MRtJObjBuilder b;
    m_rt_ext_jobj_init(&b);
    m_rt_ext_jobj_push(&b, "kind", m_rt_json_text(m_text("text_field")));
    m_rt_ext_jobj_push(&b, "id", m_rt_json_text(id));
    m_rt_ext_jobj_push(&b, "value", m_rt_json_text(value));
    return m_rt_ext_jobj_build(&b);
}

static MJson *m_rt_ext_gui_checkbox(MStr *id, bool checked) {
    MRtJObjBuilder b;
    m_rt_ext_jobj_init(&b);
    m_rt_ext_jobj_push(&b, "kind", m_rt_json_text(m_text("checkbox")));
    m_rt_ext_jobj_push(&b, "id", m_rt_json_text(id));
    m_rt_ext_jobj_push(&b, "checked", m_rt_json_bool(checked));
    return m_rt_ext_jobj_build(&b);
}

static MJson *m_rt_ext_gui_container(const char *kind, MJsonList children) {
    MRtJObjBuilder b;
    m_rt_ext_jobj_init(&b);
    m_rt_ext_jobj_push(&b, "kind", m_rt_json_text(m_text(kind)));
    m_rt_ext_jobj_push(&b, "children", m_rt_json_from_list(children));
    return m_rt_ext_jobj_build(&b);
}

static MJson *m_rt_ext_gui_column(MJsonList children) {
    return m_rt_ext_gui_container("column", children);
}

static MJson *m_rt_ext_gui_row(MJsonList children) {
    return m_rt_ext_gui_container("row", children);
}

static MJson *m_rt_ext_gui_stack(MJsonList children) {
    return m_rt_ext_gui_container("stack", children);
}

static MJson *m_rt_ext_gui_spacer(void) {
    MRtJObjBuilder b;
    m_rt_ext_jobj_init(&b);
    m_rt_ext_jobj_push(&b, "kind", m_rt_json_text(m_text("spacer")));
    return m_rt_ext_jobj_build(&b);
}

static MJson *m_rt_ext_gui_divider(void) {
    MRtJObjBuilder b;
    m_rt_ext_jobj_init(&b);
    m_rt_ext_jobj_push(&b, "kind", m_rt_json_text(m_text("divider")));
    return m_rt_ext_jobj_build(&b);
}

static MJson *m_rt_ext_gui_update_style(MJson *node, const char *key, MJson *value) {
    if (!node || node->kind != M_JSON_OBJECT) return node;
    MJson *style = m_rt_ext_json_obj_get_c(node, "style");
    if (!style || style->kind != M_JSON_OBJECT) {
        MRtJObjBuilder b;
        m_rt_ext_jobj_init(&b);
        style = m_rt_ext_jobj_build(&b);
    } else {
        style = m_rt_ext_json_copy(style);
    }
    style = m_rt_ext_json_obj_set(style, key, value);
    return m_rt_ext_json_obj_set(node, "style", style);
}

static MJson *m_rt_ext_gui_padding(MJson *node, int64_t amount) {
    return m_rt_ext_gui_update_style(node, "padding", m_rt_json_int(amount));
}
static MJson *m_rt_ext_gui_spacing(MJson *node, int64_t amount) {
    return m_rt_ext_gui_update_style(node, "spacing", m_rt_json_int(amount));
}
static MJson *m_rt_ext_gui_width(MJson *node, int64_t amount) {
    return m_rt_ext_gui_update_style(node, "width", m_rt_json_int(amount));
}
static MJson *m_rt_ext_gui_height(MJson *node, int64_t amount) {
    return m_rt_ext_gui_update_style(node, "height", m_rt_json_int(amount));
}
static MJson *m_rt_ext_gui_grow(MJson *node, int64_t amount) {
    return m_rt_ext_gui_update_style(node, "grow", m_rt_json_int(amount));
}
static MJson *m_rt_ext_gui_background(MJson *node, MStr *color) {
    return m_rt_ext_gui_update_style(node, "background", m_rt_json_text(color));
}

typedef struct MRtGuiRect {
    int64_t x, y, w, h;
} MRtGuiRect;

typedef struct MRtGuiStyle {
    int64_t padding;
    int64_t spacing;
    bool has_width;
    int64_t width;
    bool has_height;
    int64_t height;
    bool has_grow;
    int64_t grow;
    MStr *background;
} MRtGuiStyle;

static bool m_rt_ext_gui_kind_valid(const char *kind) {
    static const char *kinds[] = {"label", "button", "text_field", "checkbox", "column", "row", "stack", "spacer", "divider"};
    for (size_t i = 0; i < sizeof(kinds) / sizeof(kinds[0]); i++) {
        if (strcmp(kind, kinds[i]) == 0) return true;
    }
    return false;
}

static const char *m_rt_ext_gui_kind(MJson *node, MStr **error) {
    if (!node || node->kind != M_JSON_OBJECT) {
        *error = m_text("GUI node must be an object");
        return NULL;
    }
    MJson *kind_value = m_rt_ext_json_obj_get_c(node, "kind");
    MStr *kind_text = NULL;
    if (!kind_value || !m_rt_json_get_text_value(kind_value, &kind_text)) {
        *error = m_text("GUI node is missing a text `kind`");
        return NULL;
    }
    if (!m_rt_ext_gui_kind_valid(kind_text->data)) {
        char buffer[256];
        snprintf(buffer, sizeof buffer, "unknown GUI node kind `%s`", kind_text->data);
        *error = m_text(buffer);
        return NULL;
    }
    return kind_text->data;
}

static bool m_rt_ext_gui_style_read(MJson *node, MRtGuiStyle *style, MStr **error) {
    memset(style, 0, sizeof(*style));
    MJson *style_value = m_rt_ext_json_obj_get_c(node, "style");
    if (!style_value) return true;
    if (style_value->kind != M_JSON_OBJECT) {
        *error = m_text("GUI node `style` must be an object");
        return false;
    }
    for (size_t i = 0; i < style_value->object.len; i++) {
        const char *key = style_value->object.keys[i]->data;
        MJson *value = style_value->object.values[i];
        if (strcmp(key, "padding") == 0 || strcmp(key, "spacing") == 0 ||
            strcmp(key, "width") == 0 || strcmp(key, "height") == 0 ||
            strcmp(key, "grow") == 0) {
            int64_t amount = 0;
            if (!m_rt_json_get_int_value(value, &amount)) {
                *error = m_concat(m_text("style `"), m_concat(m_text(key), m_text("` must be an integer")));
                return false;
            }
            if (amount < 0) {
                *error = m_concat(m_text("style `"), m_concat(m_text(key), m_text("` must be non-negative")));
                return false;
            }
            if (strcmp(key, "padding") == 0) style->padding = amount;
            else if (strcmp(key, "spacing") == 0) style->spacing = amount;
            else if (strcmp(key, "width") == 0) { style->has_width = true; style->width = amount; }
            else if (strcmp(key, "height") == 0) { style->has_height = true; style->height = amount; }
            else { style->has_grow = true; style->grow = amount; }
        } else if (strcmp(key, "background") == 0) {
            MStr *color = NULL;
            if (!m_rt_json_get_text_value(value, &color)) {
                *error = m_text("style `background` must be a text colour");
                return false;
            }
            style->background = color;
        }
    }
    return true;
}

static MJsonList *m_rt_ext_gui_children(MJson *node, MStr **error) {
    MJson *children = m_rt_ext_json_obj_get_c(node, "children");
    if (!children) return NULL;
    if (children->kind != M_JSON_ARRAY) {
        *error = m_text("GUI node `children` must be an array");
        return NULL;
    }
    return &children->array;
}

static bool m_rt_ext_gui_validate(MJson *node, size_t depth, MStr **error) {
    if (depth > 64) {
        *error = m_text("GUI layout nesting is too deep (limit 64)");
        return false;
    }
    const char *kind = m_rt_ext_gui_kind(node, error);
    if (!kind) return false;
    static const char *text_keys[] = {"id", "text", "value"};
    for (size_t i = 0; i < 3; i++) {
        MJson *value = m_rt_ext_json_obj_get_c(node, text_keys[i]);
        MStr *text = NULL;
        if (value && !m_rt_json_get_text_value(value, &text)) {
            char buffer[256];
            snprintf(buffer, sizeof buffer, "GUI node `%s` must be text", text_keys[i]);
            *error = m_text(buffer);
            return false;
        }
    }
    MJson *checked = m_rt_ext_json_obj_get_c(node, "checked");
    if (checked && checked->kind != M_JSON_BOOL) {
        *error = m_text("GUI node `checked` must be a boolean");
        return false;
    }
    MRtGuiStyle style;
    if (!m_rt_ext_gui_style_read(node, &style, error)) return false;
    MJsonList *children = m_rt_ext_gui_children(node, error);
    if (*error) return false;
    bool is_container = strcmp(kind, "column") == 0 || strcmp(kind, "row") == 0 || strcmp(kind, "stack") == 0;
    if (!is_container && children && children->len > 0) {
        char buffer[256];
        snprintf(buffer, sizeof buffer, "`%s` nodes cannot have children", kind);
        *error = m_text(buffer);
        return false;
    }
    if (children) {
        for (size_t i = 0; i < children->len; i++) {
            if (!m_rt_ext_gui_validate(children->items[i], depth + 1, error)) return false;
        }
    }
    return true;
}

static int64_t m_rt_ext_gui_char_count(MStr *text) {
    if (!text) return 0;
    int64_t count = 0;
    for (size_t i = 0; i < text->len;) {
        uint32_t cp = 0;
        size_t consumed = m_rt_data_utf8_next(text->data, text->len, i, &cp);
        if (consumed == 0) consumed = 1;
        i += consumed;
        count++;
    }
    return count;
}

typedef struct MRtGuiSize {
    int64_t w, h;
} MRtGuiSize;

static const char *m_rt_ext_gui_text_prop(MJson *node, const char *key) {
    MJson *value = m_rt_ext_json_obj_get_c(node, key);
    MStr *text = NULL;
    if (value && m_rt_json_get_text_value(value, &text)) return text->data;
    return "";
}

static bool m_rt_ext_gui_intrinsic(MJson *node, size_t depth, MRtGuiSize *out, MStr **error) {
    if (depth > 64) {
        *error = m_text("GUI layout nesting is too deep (limit 64)");
        return false;
    }
    MRtGuiStyle style;
    if (!m_rt_ext_gui_style_read(node, &style, error)) return false;
    const char *kind = m_rt_ext_gui_kind(node, error);
    if (!kind) return false;
    MRtGuiSize base;
    memset(&base, 0, sizeof(base));
    if (strcmp(kind, "label") == 0) {
        int64_t chars = m_rt_ext_gui_char_count(m_text(m_rt_ext_gui_text_prop(node, "text")));
        base.w = chars > 1 ? chars : 1;
        base.h = 1;
    } else if (strcmp(kind, "button") == 0) {
        base.w = m_rt_ext_gui_char_count(m_text(m_rt_ext_gui_text_prop(node, "text"))) + 4;
        base.h = 3;
    } else if (strcmp(kind, "text_field") == 0) {
        base.w = m_rt_ext_gui_char_count(m_text(m_rt_ext_gui_text_prop(node, "value"))) + 2;
        if (base.w < 8) base.w = 8;
        base.h = 1;
    } else if (strcmp(kind, "checkbox") == 0) {
        base.w = 3;
        base.h = 1;
    } else if (strcmp(kind, "divider") == 0) {
        base.w = 0;
        base.h = 1;
    } else if (strcmp(kind, "column") == 0 || strcmp(kind, "row") == 0) {
        MJsonList *children = m_rt_ext_gui_children(node, error);
        if (*error) return false;
        size_t count = children ? children->len : 0;
        int64_t width = 0;
        int64_t height = 0;
        int64_t sum_main = 0;
        for (size_t i = 0; i < count; i++) {
            MJson *child = children->items[i];
            MRtGuiStyle child_style;
            if (!m_rt_ext_gui_style_read(child, &child_style, error)) return false;
            const char *child_kind = m_rt_ext_gui_kind(child, error);
            if (!child_kind) return false;
            int64_t grow = child_style.has_grow ? child_style.grow : (strcmp(child_kind, "spacer") == 0 ? 1 : 0);
            MRtGuiSize natural;
            if (!m_rt_ext_gui_intrinsic(child, depth + 1, &natural, error)) return false;
            int64_t child_main = 0;
            if (strcmp(kind, "column") == 0) {
                if (grow > 0) child_main = child_style.has_height ? child_style.height : 0;
                else child_main = child_style.has_height ? child_style.height : natural.h;
            } else {
                if (grow > 0) child_main = child_style.has_width ? child_style.width : 0;
                else child_main = child_style.has_width ? child_style.width : natural.w;
            }
            int64_t child_w = child_style.has_width ? child_style.width : natural.w;
            int64_t child_h = child_style.has_height ? child_style.height : natural.h;
            if (child_w > width) width = child_w;
            if (child_h > height) height = child_h;
            sum_main += child_main;
        }
        int64_t gaps = count > 1 ? style.spacing * (int64_t)(count - 1) : 0;
        int64_t inner_pad = style.padding * 2;
        if (strcmp(kind, "column") == 0) {
            base.w = width + inner_pad;
            base.h = sum_main + gaps + inner_pad;
        } else {
            base.w = sum_main + gaps + inner_pad;
            base.h = height + inner_pad;
        }
    } else if (strcmp(kind, "stack") == 0) {
        MJsonList *children = m_rt_ext_gui_children(node, error);
        if (*error) return false;
        int64_t width = 0;
        int64_t height = 0;
        size_t count = children ? children->len : 0;
        for (size_t i = 0; i < count; i++) {
            MRtGuiSize natural;
            if (!m_rt_ext_gui_intrinsic(children->items[i], depth + 1, &natural, error)) return false;
            MRtGuiStyle child_style;
            if (!m_rt_ext_gui_style_read(children->items[i], &child_style, error)) return false;
            int64_t child_w = child_style.has_width ? child_style.width : natural.w;
            int64_t child_h = child_style.has_height ? child_style.height : natural.h;
            if (child_w > width) width = child_w;
            if (child_h > height) height = child_h;
        }
        int64_t pad = style.padding * 2;
        base.w = width + pad;
        base.h = height + pad;
    }
    out->w = style.has_width ? style.width : base.w;
    out->h = style.has_height ? style.height : base.h;
    return true;
}

static MJson *m_rt_ext_gui_rect_json(MRtGuiRect rect) {
    MRtJObjBuilder b;
    m_rt_ext_jobj_init(&b);
    m_rt_ext_jobj_push(&b, "x", m_rt_json_int(rect.x));
    m_rt_ext_jobj_push(&b, "y", m_rt_json_int(rect.y));
    m_rt_ext_jobj_push(&b, "w", m_rt_json_int(rect.w));
    m_rt_ext_jobj_push(&b, "h", m_rt_json_int(rect.h));
    return m_rt_ext_jobj_build(&b);
}

static bool m_rt_ext_gui_rect_from(MJson *node, MRtGuiRect *out) {
    MJson *rect = m_rt_ext_json_obj_get_c(node, "rect");
    if (!rect) return false;
    return m_rt_ext_json_i64_c(rect, "x", &out->x) &&
           m_rt_ext_json_i64_c(rect, "y", &out->y) &&
           m_rt_ext_json_i64_c(rect, "w", &out->w) &&
           m_rt_ext_json_i64_c(rect, "h", &out->h);
}

static int64_t m_rt_ext_clamp(int64_t value, int64_t low, int64_t high) {
    if (value < low) return low;
    if (value > high) return high;
    return value;
}

static MJson *m_rt_ext_gui_node_info(MJson *node, const char *kind, MRtGuiStyle *style) {
    MRtJObjBuilder b;
    m_rt_ext_jobj_init(&b);
    m_rt_ext_jobj_push(&b, "kind", m_rt_json_text(m_text(kind)));
    MJson *id = m_rt_ext_json_obj_get_c(node, "id");
    if (id && id->kind == M_JSON_TEXT) m_rt_ext_jobj_push(&b, "id", m_rt_ext_json_copy(id));
    MJson *text = m_rt_ext_json_obj_get_c(node, "text");
    if (text && text->kind == M_JSON_TEXT) m_rt_ext_jobj_push(&b, "text", m_rt_ext_json_copy(text));
    MJson *value = m_rt_ext_json_obj_get_c(node, "value");
    if (value && value->kind == M_JSON_TEXT) m_rt_ext_jobj_push(&b, "value", m_rt_ext_json_copy(value));
    MJson *checked = m_rt_ext_json_obj_get_c(node, "checked");
    if (checked) m_rt_ext_jobj_push(&b, "checked", m_rt_ext_json_copy(checked));
    if (style->background) m_rt_ext_jobj_push(&b, "background", m_rt_json_text(style->background));
    return m_rt_ext_jobj_build(&b);
}

static MJson *m_rt_ext_gui_layout_node(MJson *node, MRtGuiRect rect, size_t depth, MStr **error) {
    if (depth > 64) {
        *error = m_text("GUI layout nesting is too deep (limit 64)");
        return NULL;
    }
    MRtGuiStyle style;
    if (!m_rt_ext_gui_style_read(node, &style, error)) return NULL;
    const char *kind = m_rt_ext_gui_kind(node, error);
    if (!kind) return NULL;
    MJsonList *children = NULL;
    MJson **laid = NULL;
    size_t laid_count = 0;
    if (strcmp(kind, "column") == 0 || strcmp(kind, "row") == 0) {
        children = m_rt_ext_gui_children(node, error);
        if (*error) return NULL;
        size_t count = children ? children->len : 0;
        MRtGuiRect inner = {
            rect.x + style.padding,
            rect.y + style.padding,
            rect.w - style.padding * 2 > 0 ? rect.w - style.padding * 2 : 0,
            rect.h - style.padding * 2 > 0 ? rect.h - style.padding * 2 : 0,
        };
        bool vertical = strcmp(kind, "column") == 0;
        int64_t inner_main = vertical ? inner.h : inner.w;
        int64_t *base_main = count ? (int64_t *)m_rt_data_alloc(count * sizeof(int64_t)) : NULL;
        int64_t *grow_factors = count ? (int64_t *)m_rt_data_alloc(count * sizeof(int64_t)) : NULL;
        int64_t base_sum = 0;
        for (size_t i = 0; i < count; i++) {
            MJson *child = children->items[i];
            MRtGuiStyle child_style;
            if (!m_rt_ext_gui_style_read(child, &child_style, error)) { free(base_main); free(grow_factors); return NULL; }
            const char *child_kind = m_rt_ext_gui_kind(child, error);
            if (!child_kind) { free(base_main); free(grow_factors); return NULL; }
            int64_t grow = child_style.has_grow ? child_style.grow : (strcmp(child_kind, "spacer") == 0 ? 1 : 0);
            MRtGuiSize natural;
            if (!m_rt_ext_gui_intrinsic(child, depth + 1, &natural, error)) { free(base_main); free(grow_factors); return NULL; }
            int64_t child_base;
            if (vertical) {
                if (grow > 0) child_base = child_style.has_height ? child_style.height : 0;
                else child_base = child_style.has_height ? child_style.height : natural.h;
            } else {
                if (grow > 0) child_base = child_style.has_width ? child_style.width : 0;
                else child_base = child_style.has_width ? child_style.width : natural.w;
            }
            base_main[i] = child_base;
            grow_factors[i] = grow;
            base_sum += child_base;
        }
        int64_t gaps = count > 1 ? style.spacing * (int64_t)(count - 1) : 0;
        int64_t remaining = inner_main - gaps - base_sum;
        if (remaining < 0) remaining = 0;
        int64_t total_grow = 0;
        for (size_t i = 0; i < count; i++) total_grow += grow_factors[i];
        int64_t last_grow = -1;
        for (size_t i = 0; i < count; i++) if (grow_factors[i] > 0) last_grow = (int64_t)i;
        int64_t distributed = 0;
        int64_t cursor = vertical ? inner.y : inner.x;
        laid = count ? (MJson **)m_rt_data_alloc(count * sizeof(MJson *)) : NULL;
        laid_count = count;
        for (size_t i = 0; i < count; i++) {
            MJson *child = children->items[i];
            MRtGuiStyle child_style;
            if (!m_rt_ext_gui_style_read(child, &child_style, error)) { free(base_main); free(grow_factors); return NULL; }
            int64_t factor = grow_factors[i];
            int64_t main_size = base_main[i];
            if (factor > 0 && total_grow > 0) {
                int64_t share = ((int64_t)i == last_grow) ? (remaining - distributed)
                                                          : (remaining * factor / total_grow);
                distributed += share;
                main_size += share;
            }
            MRtGuiRect child_rect;
            if (vertical) {
                int64_t child_width = child_style.has_width ? child_style.width : inner.w;
                child_width = m_rt_ext_clamp(child_width, 0, inner.w);
                child_rect = (MRtGuiRect){inner.x, cursor, child_width, main_size};
            } else {
                int64_t child_height = child_style.has_height ? child_style.height : inner.h;
                child_height = m_rt_ext_clamp(child_height, 0, inner.h);
                child_rect = (MRtGuiRect){cursor, inner.y, main_size, child_height};
            }
            laid[i] = m_rt_ext_gui_layout_node(child, child_rect, depth + 1, error);
            if (!laid[i]) { free(base_main); free(grow_factors); return NULL; }
            cursor += main_size + style.spacing;
        }
        free(base_main);
        free(grow_factors);
    } else if (strcmp(kind, "stack") == 0) {
        children = m_rt_ext_gui_children(node, error);
        if (*error) return NULL;
        size_t count = children ? children->len : 0;
        MRtGuiRect inner = {
            rect.x + style.padding,
            rect.y + style.padding,
            rect.w - style.padding * 2 > 0 ? rect.w - style.padding * 2 : 0,
            rect.h - style.padding * 2 > 0 ? rect.h - style.padding * 2 : 0,
        };
        laid = count ? (MJson **)m_rt_data_alloc(count * sizeof(MJson *)) : NULL;
        laid_count = count;
        for (size_t i = 0; i < count; i++) {
            MJson *child = children->items[i];
            MRtGuiStyle child_style;
            if (!m_rt_ext_gui_style_read(child, &child_style, error)) return NULL;
            MRtGuiRect child_rect = {
                inner.x,
                inner.y,
                m_rt_ext_clamp(child_style.has_width ? child_style.width : inner.w, 0, inner.w),
                m_rt_ext_clamp(child_style.has_height ? child_style.height : inner.h, 0, inner.h),
            };
            laid[i] = m_rt_ext_gui_layout_node(child, child_rect, depth + 1, error);
            if (!laid[i]) return NULL;
        }
    }
    MRtJObjBuilder b;
    m_rt_ext_jobj_init(&b);
    m_rt_ext_jobj_push(&b, "kind", m_rt_json_text(m_text(kind)));
    MJson *id = m_rt_ext_json_obj_get_c(node, "id");
    if (id && id->kind == M_JSON_TEXT) m_rt_ext_jobj_push(&b, "id", m_rt_ext_json_copy(id));
    m_rt_ext_jobj_push(&b, "rect", m_rt_ext_gui_rect_json(rect));
    m_rt_ext_jobj_push(&b, "node", m_rt_ext_gui_node_info(node, kind, &style));
    m_rt_ext_jobj_push(&b, "children", m_rt_json_array(laid_count, laid));
    return m_rt_ext_jobj_build(&b);
}

static bool m_rt_ext_gui_layout(MJson *root, int64_t available_width, int64_t available_height,
                                MJson **out, MStr **error) {
    if (available_width < 0 || available_height < 0) {
        *error = m_text("available width and height must be non-negative");
        return false;
    }
    if (!m_rt_ext_gui_validate(root, 0, error)) return false;
    MRtGuiStyle style;
    if (!m_rt_ext_gui_style_read(root, &style, error)) return false;
    int64_t width = m_rt_ext_clamp(style.has_width ? style.width : available_width, 0, available_width);
    int64_t height = m_rt_ext_clamp(style.has_height ? style.height : available_height, 0, available_height);
    MRtGuiRect rect = {0, 0, width, height};
    *out = m_rt_ext_gui_layout_node(root, rect, 0, error);
    return *out != NULL;
}

static bool m_rt_ext_gui_contains(MRtGuiRect rect, int64_t x, int64_t y) {
    return x >= rect.x && y >= rect.y && x < rect.x + rect.w && y < rect.y + rect.h;
}

static MJson *m_rt_ext_gui_hit_node(MJson *node, int64_t x, int64_t y) {
    MRtGuiRect rect;
    if (!m_rt_ext_gui_rect_from(node, &rect)) return NULL;
    if (!m_rt_ext_gui_contains(rect, x, y)) return NULL;
    MJsonList *children = m_rt_ext_gui_children(node, &(MStr *){NULL});
    if (children) {
        for (size_t i = children->len; i > 0; i--) {
            MJson *hit = m_rt_ext_gui_hit_node(children->items[i - 1], x, y);
            if (hit) return hit;
        }
    }
    return m_rt_ext_json_copy(node);
}

static MJson *m_rt_ext_gui_hit_test(MJson *layout, int64_t x, int64_t y) {
    return m_rt_ext_gui_hit_node(layout, x, y);
}

static MJson *m_rt_ext_gui_dispatch(MJson *layout, MJson *event) {
    MRtJObjBuilder empty;
    m_rt_ext_jobj_init(&empty);
    m_rt_ext_jobj_push(&empty, "handled", m_rt_json_bool(false));
    m_rt_ext_jobj_push(&empty, "target", m_rt_json_null());
    m_rt_ext_jobj_push(&empty, "actions", m_rt_json_array(0, NULL));
    MJson *result = m_rt_ext_jobj_build(&empty);
    MJson *type_value = m_rt_ext_json_obj_get_c(event, "type");
    MStr *type_text = NULL;
    if (!type_value || !m_rt_json_get_text_value(type_value, &type_text) ||
        strcmp(type_text->data, "click") != 0) {
        return result;
    }
    int64_t x = 0, y = 0;
    if (!m_rt_ext_json_i64_c(event, "x", &x) || !m_rt_ext_json_i64_c(event, "y", &y)) return result;
    MJson *hit = m_rt_ext_gui_hit_test(layout, x, y);
    if (!hit) return result;
    MJson *target = m_rt_ext_json_obj_get_c(hit, "id");
    result = m_rt_ext_json_obj_set(result, "target", target ? m_rt_ext_json_copy(target) : m_rt_json_null());
    const char *kind = m_rt_ext_json_text_c(hit, "kind");
    if (strcmp(kind, "button") != 0 && strcmp(kind, "checkbox") != 0 && strcmp(kind, "text_field") != 0)
        return result;
    const char *id = m_rt_ext_json_text_c(hit, "id");
    if (!id[0]) return result;
    MRtJObjBuilder action;
    m_rt_ext_jobj_init(&action);
    m_rt_ext_jobj_push(&action, "type", m_rt_json_text(m_text("click")));
    m_rt_ext_jobj_push(&action, "id", m_rt_json_text(m_text(id)));
    m_rt_ext_jobj_push(&action, "kind", m_rt_json_text(m_text(kind)));
    MJson *info = m_rt_ext_json_obj_get_c(hit, "node");
    if (strcmp(kind, "checkbox") == 0) {
        bool checked = false;
        MJson *checked_value = info ? m_rt_ext_json_obj_get_c(info, "checked") : NULL;
        if (checked_value) m_rt_json_get_bool_value(checked_value, &checked);
        m_rt_ext_jobj_push(&action, "value", m_rt_json_bool(!checked));
    } else if (strcmp(kind, "text_field") == 0) {
        MJson *value = info ? m_rt_ext_json_obj_get_c(info, "value") : NULL;
        m_rt_ext_jobj_push(&action, "value", value ? m_rt_ext_json_copy(value) : m_rt_json_text(m_text("")));
    }
    MJson *action_json = m_rt_ext_jobj_build(&action);
    MJson *actions = m_rt_json_array(1, &action_json);
    result = m_rt_ext_json_obj_set(result, "handled", m_rt_json_bool(true));
    result = m_rt_ext_json_obj_set(result, "actions", actions);
    return result;
}

static MStr *m_rt_ext_gui_widget_label(MJson *node) {
    const char *kind = m_rt_ext_json_text_c(node, "kind");
    MJson *info = m_rt_ext_json_obj_get_c(node, "node");
    if (!info) return m_text("");
    if (strcmp(kind, "label") == 0) return m_text(m_rt_ext_json_text_c(info, "text"));
    if (strcmp(kind, "button") == 0) return m_text(m_rt_ext_json_text_c(info, "text"));
    if (strcmp(kind, "text_field") == 0) return m_text(m_rt_ext_json_text_c(info, "value"));
    if (strcmp(kind, "checkbox") == 0) {
        bool checked = false;
        MJson *value = m_rt_ext_json_obj_get_c(info, "checked");
        if (value) m_rt_json_get_bool_value(value, &checked);
        return m_text(checked ? "[x]" : "[ ]");
    }
    return m_text("");
}

static void m_rt_ext_gui_set_cell(MBuf *canvas_rows, size_t rows, size_t cols, int64_t x, int64_t y, char value) {
    if (x < 0 || y < 0 || (size_t)y >= rows || (size_t)x >= cols) return;
    canvas_rows->data[(size_t)y * cols + (size_t)x] = value;
}

static void m_rt_ext_gui_write_clipped(MBuf *canvas, size_t rows, size_t cols, int64_t x, int64_t y,
                                       int64_t max_width, MStr *text) {
    if (max_width <= 0 || !text) return;
    int64_t written = 0;
    for (size_t i = 0; i < text->len && written < max_width;) {
        uint32_t cp = 0;
        size_t consumed = m_rt_data_utf8_next(text->data, text->len, i, &cp);
        if (consumed == 0) { consumed = 1; cp = '?'; }
        i += consumed;
        /* ASCII preview: non-ASCII scalars become '?' (one cell). */
        char cell = cp < 128 ? (char)cp : '?';
        m_rt_ext_gui_set_cell(canvas, rows, cols, x + written, y, cell);
        written++;
    }
}

static void m_rt_ext_gui_draw_box(MBuf *canvas, size_t rows, size_t cols, MRtGuiRect rect) {
    if (rect.w < 2 || rect.h < 2) return;
    int64_t right = rect.x + rect.w - 1;
    int64_t bottom = rect.y + rect.h - 1;
    for (int64_t x = rect.x; x <= right; x++) {
        m_rt_ext_gui_set_cell(canvas, rows, cols, x, rect.y, '-');
        m_rt_ext_gui_set_cell(canvas, rows, cols, x, bottom, '-');
    }
    for (int64_t y = rect.y; y <= bottom; y++) {
        m_rt_ext_gui_set_cell(canvas, rows, cols, rect.x, y, '|');
        m_rt_ext_gui_set_cell(canvas, rows, cols, right, y, '|');
    }
    m_rt_ext_gui_set_cell(canvas, rows, cols, rect.x, rect.y, '+');
    m_rt_ext_gui_set_cell(canvas, rows, cols, right, rect.y, '+');
    m_rt_ext_gui_set_cell(canvas, rows, cols, rect.x, bottom, '+');
    m_rt_ext_gui_set_cell(canvas, rows, cols, right, bottom, '+');
}

static void m_rt_ext_gui_draw_node(MBuf *canvas, size_t rows, size_t cols, MJson *node) {
    MRtGuiRect rect;
    if (!m_rt_ext_gui_rect_from(node, &rect)) return;
    const char *kind = m_rt_ext_json_text_c(node, "kind");
    if (!kind[0] || strcmp(kind, "spacer") == 0) return;
    if (strcmp(kind, "divider") == 0) {
        int64_t y = rect.y + rect.h / 2;
        for (int64_t x = rect.x; x < rect.x + rect.w; x++)
            m_rt_ext_gui_set_cell(canvas, rows, cols, x, y, '-');
        return;
    }
    bool container = strcmp(kind, "column") == 0 || strcmp(kind, "row") == 0 || strcmp(kind, "stack") == 0;
    if (container) {
        m_rt_ext_gui_draw_box(canvas, rows, cols, rect);
    } else {
        MStr *label = m_rt_ext_gui_widget_label(node);
        if (rect.w >= 2 && rect.h >= 2) {
            m_rt_ext_gui_draw_box(canvas, rows, cols, rect);
            if (rect.w > 2 && rect.h > 2)
                m_rt_ext_gui_write_clipped(canvas, rows, cols, rect.x + 1, rect.y + 1, rect.w - 2, label);
        } else {
            m_rt_ext_gui_write_clipped(canvas, rows, cols, rect.x, rect.y, rect.w, label);
        }
    }
    MJsonList *children = m_rt_ext_gui_children(node, &(MStr *){NULL});
    if (children) {
        for (size_t i = 0; i < children->len; i++)
            m_rt_ext_gui_draw_node(canvas, rows, cols, children->items[i]);
    }
}

static MStr *m_rt_ext_gui_render_text(MJson *layout) {
    MRtGuiRect root;
    if (!m_rt_ext_gui_rect_from(layout, &root) || root.w <= 0 || root.h <= 0) return m_text("");
    size_t cols = (size_t)(root.w > 100 ? 100 : root.w);
    size_t rows = (size_t)(root.h > 40 ? 40 : root.h);
    MBuf canvas;
    memset(&canvas, 0, sizeof(canvas));
    for (size_t i = 0; i < rows * cols; i++) m_buf_push(&canvas, " ", 1);
    m_rt_ext_gui_draw_node(&canvas, rows, cols, layout);
    MBuf out;
    memset(&out, 0, sizeof(out));
    for (size_t y = 0; y < rows; y++) {
        size_t end = cols;
        while (end > 0 && canvas.data[y * cols + end - 1] == ' ') end--;
        m_buf_push(&out, canvas.data + y * cols, end);
        m_buf_push(&out, "\n", 1);
    }
    return m_buf_text(&out);
}

static void m_rt_ext_gui_xml_escape(MBuf *out, MStr *value) {
    for (size_t i = 0; i < value->len; i++) {
        char c = value->data[i];
        if (c == '&') m_buf_push(out, "&amp;", 5);
        else if (c == '<') m_buf_push(out, "&lt;", 4);
        else if (c == '>') m_buf_push(out, "&gt;", 4);
        else if (c == '"') m_buf_push(out, "&quot;", 6);
        else if (c == '\'') m_buf_push(out, "&apos;", 6);
        else m_buf_push(out, &c, 1);
    }
}

typedef struct MRtGuiPalette {
    const char *background;
    const char *surface;
    const char *text;
    const char *accent;
    const char *border;
} MRtGuiPalette;

static MRtGuiPalette m_rt_ext_gui_palette(const char *name) {
    MRtGuiPalette light = {"#ffffff", "#f5f7fa", "#1f2933", "#2563eb", "#cbd2d9"};
    MRtGuiPalette dark = {"#0f172a", "#1e293b", "#e2e8f0", "#60a5fa", "#475569"};
    if (name && strcasecmp(name, "dark") == 0) return dark;
    return light;
}

static MJson *m_rt_ext_gui_theme(MStr *name) {
    const char *normalized = (name && strcasecmp(name->data, "dark") == 0) ? "dark" : "light";
    MRtGuiPalette p = m_rt_ext_gui_palette(normalized);
    MRtJObjBuilder b;
    m_rt_ext_jobj_init(&b);
    m_rt_ext_jobj_push(&b, "name", m_rt_json_text(m_text(normalized)));
    m_rt_ext_jobj_push(&b, "background", m_rt_json_text(m_text(p.background)));
    m_rt_ext_jobj_push(&b, "surface", m_rt_json_text(m_text(p.surface)));
    m_rt_ext_jobj_push(&b, "text", m_rt_json_text(m_text(p.text)));
    m_rt_ext_jobj_push(&b, "accent", m_rt_json_text(m_text(p.accent)));
    m_rt_ext_jobj_push(&b, "border", m_rt_json_text(m_text(p.border)));
    return m_rt_ext_jobj_build(&b);
}

static void m_rt_ext_gui_svg_node(MBuf *out, MJson *node, MRtGuiPalette *palette, bool is_root) {
    MRtGuiRect rect;
    if (!m_rt_ext_gui_rect_from(node, &rect)) return;
    const char *kind = m_rt_ext_json_text_c(node, "kind");
    if (!kind[0] || strcmp(kind, "spacer") == 0) return;
    char buffer[512];
    if (strcmp(kind, "divider") == 0) {
        int64_t y = rect.y + rect.h / 2;
        snprintf(buffer, sizeof buffer,
                 "  <line x1=\"%" PRId64 "\" y1=\"%" PRId64 "\" x2=\"%" PRId64 "\" y2=\"%" PRId64 "\" stroke=\"%s\" stroke-width=\"1\"/>\n",
                 rect.x, y, rect.x + rect.w, y, palette->border);
        m_buf_push(out, buffer, strlen(buffer));
        return;
    }
    MJson *info = m_rt_ext_json_obj_get_c(node, "node");
    const char *background = info ? m_rt_ext_json_text_c(info, "background") : "";
    const char *fill = strcmp(kind, "button") == 0 ? palette->accent
                       : background[0] ? background
                       : is_root ? palette->background : palette->surface;
    snprintf(buffer, sizeof buffer,
             "  <rect x=\"%" PRId64 "\" y=\"%" PRId64 "\" width=\"%" PRId64 "\" height=\"%" PRId64 "\" rx=\"4\" fill=\"%s\" stroke=\"%s\"/>\n",
             rect.x, rect.y, rect.w, rect.h, fill, palette->border);
    m_buf_push(out, buffer, strlen(buffer));
    MStr *label = m_rt_ext_gui_widget_label(node);
    if (label->len > 0 && rect.w > 6 && rect.h >= 1) {
        const char *label_fill = strcmp(kind, "button") == 0 ? palette->background : palette->text;
        int64_t baseline = rect.h <= 2 ? rect.y + 12 : rect.y + rect.h / 2 + 5;
        snprintf(buffer, sizeof buffer,
                 "  <text x=\"%" PRId64 "\" y=\"%" PRId64 "\" fill=\"%s\" font-family=\"sans-serif\" font-size=\"14\">",
                 rect.x + 6, baseline, label_fill);
        m_buf_push(out, buffer, strlen(buffer));
        m_rt_ext_gui_xml_escape(out, label);
        m_buf_push(out, "</text>\n", 8);
    }
    MJsonList *children = m_rt_ext_gui_children(node, &(MStr *){NULL});
    if (children) {
        for (size_t i = 0; i < children->len; i++)
            m_rt_ext_gui_svg_node(out, children->items[i], palette, false);
    }
}

static MStr *m_rt_ext_gui_render_svg(MJson *layout, MStr *theme) {
    MRtGuiPalette palette = m_rt_ext_gui_palette(theme ? theme->data : "light");
    MRtGuiRect root = {0, 0, 1, 1};
    m_rt_ext_gui_rect_from(layout, &root);
    int64_t width = root.w > 1 ? root.w : 1;
    int64_t height = root.h > 1 ? root.h : 1;
    MBuf out;
    memset(&out, 0, sizeof(out));
    char buffer[512];
    snprintf(buffer, sizeof buffer,
             "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"%" PRId64 "\" height=\"%" PRId64 "\" viewBox=\"0 0 %" PRId64 " %" PRId64 "\">\n",
             width, height, width, height);
    m_buf_push(&out, buffer, strlen(buffer));
    snprintf(buffer, sizeof buffer,
             "  <rect x=\"0\" y=\"0\" width=\"%" PRId64 "\" height=\"%" PRId64 "\" fill=\"%s\"/>\n",
             width, height, palette.background);
    m_buf_push(&out, buffer, strlen(buffer));
    m_rt_ext_gui_svg_node(&out, layout, &palette, true);
    m_buf_push(&out, "</svg>\n", 7);
    return m_buf_text(&out);
}

/* ------------------------------------------------------------------------ */
/* std.media: images                                                        */
/* ------------------------------------------------------------------------ */

typedef struct MRtImage {
    int64_t width;
    int64_t height;
    uint8_t *pixels; /* RGBA, row-major */
} MRtImage;

static bool m_rt_ext_image_new(int64_t width, int64_t height, MRtImage **out, MStr **error) {
    if (width <= 0 || height <= 0) {
        *error = m_text("image width and height must be positive");
        return false;
    }
    if (width > 100000 || height > 100000 || (uint64_t)width * (uint64_t)height > (uint64_t)(1u << 28)) {
        *error = m_text("image dimensions are too large");
        return false;
    }
    MRtImage *image = (MRtImage *)m_rt_data_alloc(sizeof(MRtImage));
    image->width = width;
    image->height = height;
    image->pixels = (uint8_t *)m_rt_data_alloc((size_t)width * (size_t)height * 4);
    memset(image->pixels, 0, (size_t)width * (size_t)height * 4);
    *out = image;
    return true;
}

static MRtImage *m_rt_ext_image_copy(MRtImage *image) {
    MRtImage *copy = (MRtImage *)m_rt_data_alloc(sizeof(MRtImage));
    copy->width = image->width;
    copy->height = image->height;
    size_t bytes = (size_t)image->width * (size_t)image->height * 4;
    copy->pixels = (uint8_t *)m_rt_data_alloc(bytes);
    memcpy(copy->pixels, image->pixels, bytes);
    return copy;
}

static void m_rt_ext_image_fill(MRtImage *image, uint8_t r, uint8_t g, uint8_t b, uint8_t a) {
    size_t count = (size_t)image->width * (size_t)image->height;
    for (size_t i = 0; i < count; i++) {
        image->pixels[i * 4] = r;
        image->pixels[i * 4 + 1] = g;
        image->pixels[i * 4 + 2] = b;
        image->pixels[i * 4 + 3] = a;
    }
}

static uint8_t m_rt_ext_clamp_byte(int64_t value) {
    if (value < 0) return 0;
    if (value > 255) return 255;
    return (uint8_t)value;
}

static bool m_rt_ext_image_new_filled(int64_t width, int64_t height, int64_t r, int64_t g,
                                      int64_t b, int64_t a, MRtImage **out, MStr **error) {
    if (width < 0 || height < 0) {
        *error = m_text("image size must be non-negative");
        return false;
    }
    MRtImage *image = NULL;
    if (!m_rt_ext_image_new(width, height, &image, error)) return false;
    m_rt_ext_image_fill(image, m_rt_ext_clamp_byte(r), m_rt_ext_clamp_byte(g),
                        m_rt_ext_clamp_byte(b), m_rt_ext_clamp_byte(a));
    *out = image;
    return true;
}

static bool m_rt_ext_image_from_rgba(int64_t width, int64_t height, MIntList bytes,
                                     MRtImage **out, MStr **error) {
    if (width < 0 || height < 0) {
        *error = m_text("image size must be non-negative");
        return false;
    }
    if (width <= 0 || height <= 0) {
        *error = m_text("image width and height must be positive");
        return false;
    }
    size_t needed = (size_t)width * (size_t)height * 4;
    if (bytes.len != needed) {
        char buffer[256];
        snprintf(buffer, sizeof buffer, "RGBA pixel data has %zu bytes but a %" PRId64 "x%" PRId64 " image needs %zu",
                 bytes.len, width, height, needed);
        *error = m_text(buffer);
        return false;
    }
    for (size_t i = 0; i < bytes.len; i++) {
        if (bytes.items[i] < 0 || bytes.items[i] > 255) {
            *error = m_text("RGBA bytes must be between 0 and 255");
            return false;
        }
    }
    MRtImage *image = NULL;
    if (!m_rt_ext_image_new(width, height, &image, error)) return false;
    for (size_t i = 0; i < needed; i++) image->pixels[i] = (uint8_t)bytes.items[i];
    *out = image;
    return true;
}

static void m_rt_ext_put_u16le(MBuf *out, uint16_t value) {
    char bytes[2] = {(char)(value & 0xFF), (char)((value >> 8) & 0xFF)};
    m_buf_push(out, bytes, 2);
}
static void m_rt_ext_put_u32le(MBuf *out, uint32_t value) {
    char bytes[4] = {(char)(value & 0xFF), (char)((value >> 8) & 0xFF),
                     (char)((value >> 16) & 0xFF), (char)((value >> 24) & 0xFF)};
    m_buf_push(out, bytes, 4);
}
static uint16_t m_rt_ext_get_u16le(const uint8_t *bytes) {
    return (uint16_t)(bytes[0] | ((uint16_t)bytes[1] << 8));
}
static uint32_t m_rt_ext_get_u32le(const uint8_t *bytes) {
    return (uint32_t)bytes[0] | ((uint32_t)bytes[1] << 8) | ((uint32_t)bytes[2] << 16) | ((uint32_t)bytes[3] << 24);
}

static MIntList m_rt_ext_image_to_ppm(MRtImage *image) {
    MBuf out;
    memset(&out, 0, sizeof(out));
    char header[64];
    snprintf(header, sizeof header, "P6\n%" PRId64 " %" PRId64 "\n255\n", image->width, image->height);
    m_buf_push(&out, header, strlen(header));
    for (size_t i = 0; i < (size_t)image->width * (size_t)image->height; i++) {
        m_buf_push(&out, (const char *)&image->pixels[i * 4], 3);
    }
    MIntList list;
    list.len = out.len;
    list.items = out.len ? (int64_t *)m_rt_data_alloc(out.len * sizeof(int64_t)) : NULL;
    for (size_t i = 0; i < out.len; i++) list.items[i] = (uint8_t)out.data[i];
    return list;
}

static MIntList m_rt_ext_image_to_bmp(MRtImage *image) {
    size_t row = (((size_t)image->width * 3 + 3) / 4) * 4;
    size_t pixel_bytes = row * (size_t)image->height;
    size_t file_size = 54 + pixel_bytes;
    MBuf out;
    memset(&out, 0, sizeof(out));
    m_buf_push(&out, "BM", 2);
    m_rt_ext_put_u32le(&out, (uint32_t)file_size);
    m_rt_ext_put_u16le(&out, 0);
    m_rt_ext_put_u16le(&out, 0);
    m_rt_ext_put_u32le(&out, 54);
    m_rt_ext_put_u32le(&out, 40);
    m_rt_ext_put_u32le(&out, (uint32_t)(int32_t)image->width);
    m_rt_ext_put_u32le(&out, (uint32_t)(int32_t)image->height);
    m_rt_ext_put_u16le(&out, 1);
    m_rt_ext_put_u16le(&out, 24);
    m_rt_ext_put_u32le(&out, 0);
    m_rt_ext_put_u32le(&out, (uint32_t)pixel_bytes);
    m_rt_ext_put_u32le(&out, 2835);
    m_rt_ext_put_u32le(&out, 2835);
    m_rt_ext_put_u32le(&out, 0);
    m_rt_ext_put_u32le(&out, 0);
    for (int64_t y = image->height - 1; y >= 0; y--) {
        size_t start = out.len;
        for (int64_t x = 0; x < image->width; x++) {
            size_t offset = ((size_t)y * (size_t)image->width + (size_t)x) * 4;
            char rgb[3] = {(char)image->pixels[offset + 2], (char)image->pixels[offset + 1], (char)image->pixels[offset]};
            m_buf_push(&out, rgb, 3);
        }
        while (out.len < start + row) m_buf_push(&out, "\0", 1);
    }
    MIntList list;
    list.len = out.len;
    list.items = out.len ? (int64_t *)m_rt_data_alloc(out.len * sizeof(int64_t)) : NULL;
    for (size_t i = 0; i < out.len; i++) list.items[i] = (uint8_t)out.data[i];
    return list;
}

static bool m_rt_ext_bytes_valid(MIntList bytes, uint8_t **out, size_t *out_len, MStr **error) {
    *out_len = bytes.len;
    *out = bytes.len ? (uint8_t *)m_rt_data_alloc(bytes.len) : NULL;
    for (size_t i = 0; i < bytes.len; i++) {
        if (bytes.items[i] < 0 || bytes.items[i] > 255) {
            free(*out);
            *out = NULL;
            *error = m_text("byte values must be between 0 and 255");
            return false;
        }
        (*out)[i] = (uint8_t)bytes.items[i];
    }
    return true;
}

static bool m_rt_ext_ppm_next_token(const uint8_t *data, size_t len, size_t *pos, MStr **out) {
    while (*pos < len) {
        uint8_t c = data[*pos];
        if (c == '#') {
            while (*pos < len && data[*pos] != '\n') (*pos)++;
        } else if (c == ' ' || c == '\t' || c == '\r' || c == '\n') {
            (*pos)++;
        } else break;
    }
    size_t start = *pos;
    while (*pos < len && data[*pos] != ' ' && data[*pos] != '\t' && data[*pos] != '\r' && data[*pos] != '\n' && data[*pos] != '#')
        (*pos)++;
    if (*pos == start) return false;
    *out = m_text_n((const char *)data + start, *pos - start);
    return true;
}

static bool m_rt_ext_ppm_number(const uint8_t *data, size_t len, size_t *pos, int64_t *out, MStr **error) {
    MStr *token = NULL;
    if (!m_rt_ext_ppm_next_token(data, len, pos, &token)) {
        *error = m_text("invalid PPM number");
        return false;
    }
    errno = 0;
    char *end = NULL;
    long long value = strtoll(token->data, &end, 10);
    if (errno == ERANGE || end == token->data || *end != '\0' || value < 0) {
        *error = m_concat(m_text("invalid PPM number `"), m_concat(token, m_text("`")));
        return false;
    }
    *out = (int64_t)value;
    return true;
}

static bool m_rt_ext_image_from_ppm(MIntList bytes, MRtImage **out, MStr **error) {
    uint8_t *data = NULL;
    size_t len = 0;
    if (!m_rt_ext_bytes_valid(bytes, &data, &len, error)) return false;
    size_t pos = 0;
    MStr *magic = NULL;
    if (!m_rt_ext_ppm_next_token(data, len, &pos, &magic)) {
        free(data);
        *error = m_text("invalid PPM header");
        return false;
    }
    bool binary;
    if (strcmp(magic->data, "P6") == 0) binary = true;
    else if (strcmp(magic->data, "P3") == 0) binary = false;
    else {
        int64_t dummy = 0;
        *error = m_concat(m_text("unsupported PPM magic `"), m_concat(magic, m_text("`; expected P6 or P3")));
        free(data);
        (void)dummy;
        return false;
    }
    int64_t width = 0, height = 0, max_value = 0;
    if (!m_rt_ext_ppm_number(data, len, &pos, &width, error) ||
        !m_rt_ext_ppm_number(data, len, &pos, &height, error) ||
        !m_rt_ext_ppm_number(data, len, &pos, &max_value, error)) {
        free(data);
        return false;
    }
    if (width <= 0 || height <= 0) {
        *error = m_text("PPM width and height must be positive");
        free(data);
        return false;
    }
    if (max_value <= 0 || max_value > 255) {
        char buffer[128];
        snprintf(buffer, sizeof buffer, "PPM max value %" PRId64 " is outside 1..=255", max_value);
        *error = m_text(buffer);
        free(data);
        return false;
    }
    MRtImage *image = NULL;
    if (!m_rt_ext_image_new(width, height, &image, error)) { free(data); return false; }
    size_t pixels = (size_t)width * (size_t)height;
    if (binary) {
        if (pos >= len) {
            *error = m_text("PPM data is missing after the header");
            free(data);
            return false;
        }
        uint8_t sep = data[pos];
        if (!(sep == ' ' || sep == '\t' || sep == '\r' || sep == '\n')) {
            *error = m_text("PPM header must be followed by whitespace");
            free(data);
            return false;
        }
        pos++;
        if (sep == '\r' && pos < len && data[pos] == '\n') pos++;
        if (pos + pixels * 3 > len) {
            *error = m_text("PPM binary data is truncated");
            free(data);
            return false;
        }
        for (size_t i = 0; i < pixels; i++) {
            for (int c = 0; c < 3; c++) {
                size_t value = data[pos + i * 3 + (size_t)c];
                if ((int64_t)value > max_value) {
                    *error = m_text("PPM sample exceeds max value");
                    free(data);
                    return false;
                }
                image->pixels[i * 4 + (size_t)c] = (uint8_t)((value * 255 + (size_t)max_value / 2) / (size_t)max_value);
            }
            image->pixels[i * 4 + 3] = 255;
        }
    } else {
        for (size_t i = 0; i < pixels; i++) {
            for (int c = 0; c < 3; c++) {
                int64_t value = 0;
                if (!m_rt_ext_ppm_number(data, len, &pos, &value, error)) { free(data); return false; }
                if (value > max_value) {
                    *error = m_text("PPM sample exceeds max value");
                    free(data);
                    return false;
                }
                image->pixels[i * 4 + (size_t)c] = (uint8_t)((value * 255 + max_value / 2) / max_value);
            }
            image->pixels[i * 4 + 3] = 255;
        }
    }
    free(data);
    *out = image;
    return true;
}

static bool m_rt_ext_image_from_bmp(MIntList bytes, MRtImage **out, MStr **error) {
    uint8_t *data = NULL;
    size_t len = 0;
    if (!m_rt_ext_bytes_valid(bytes, &data, &len, error)) return false;
    if (len < 54) { *error = m_text("BMP file is too small"); free(data); return false; }
    if (data[0] != 'B' || data[1] != 'M') { *error = m_text("not a BMP file (missing BM signature)"); free(data); return false; }
    uint32_t data_offset = m_rt_ext_get_u32le(data + 10);
    uint32_t dib_size = m_rt_ext_get_u32le(data + 14);
    if (dib_size < 40) {
        char buffer[128];
        snprintf(buffer, sizeof buffer, "unsupported BMP header size %u", dib_size);
        *error = m_text(buffer);
        free(data);
        return false;
    }
    int32_t width = (int32_t)m_rt_ext_get_u32le(data + 18);
    int32_t height_raw = (int32_t)m_rt_ext_get_u32le(data + 22);
    uint16_t planes = m_rt_ext_get_u16le(data + 26);
    uint16_t bits = m_rt_ext_get_u16le(data + 28);
    uint32_t compression = m_rt_ext_get_u32le(data + 30);
    if (width <= 0) { *error = m_text("BMP width must be positive"); free(data); return false; }
    if (height_raw == 0) { *error = m_text("BMP height must not be zero"); free(data); return false; }
    if (planes != 1) {
        char buffer[128]; snprintf(buffer, sizeof buffer, "BMP planes must be 1, found %u", planes);
        *error = m_text(buffer); free(data); return false;
    }
    if (bits != 24 && bits != 32) {
        char buffer[128]; snprintf(buffer, sizeof buffer, "unsupported BMP bit depth %u; expected 24 or 32", bits);
        *error = m_text(buffer); free(data); return false;
    }
    if (compression != 0) {
        char buffer[160]; snprintf(buffer, sizeof buffer, "unsupported BMP compression %u; only BI_RGB is supported", compression);
        *error = m_text(buffer); free(data); return false;
    }
    bool top_down = height_raw < 0;
    int64_t height = height_raw < 0 ? -(int64_t)height_raw : (int64_t)height_raw;
    size_t bpp = bits / 8;
    size_t stride = (((size_t)width * bpp + 3) / 4) * 4;
    if ((uint64_t)data_offset + (uint64_t)stride * (uint64_t)height > len) {
        *error = m_text("BMP pixel data is truncated");
        free(data);
        return false;
    }
    MRtImage *image = NULL;
    if (!m_rt_ext_image_new(width, height, &image, error)) { free(data); return false; }
    for (int64_t row = 0; row < height; row++) {
        int64_t y = top_down ? row : height - 1 - row;
        size_t src_row = data_offset + (size_t)row * stride;
        for (int64_t x = 0; x < width; x++) {
            size_t src = src_row + (size_t)x * bpp;
            size_t dst = ((size_t)y * (size_t)width + (size_t)x) * 4;
            image->pixels[dst] = data[src + 2];
            image->pixels[dst + 1] = data[src + 1];
            image->pixels[dst + 2] = data[src];
            image->pixels[dst + 3] = bpp == 4 ? data[src + 3] : 255;
        }
    }
    free(data);
    *out = image;
    return true;
}

static bool m_rt_ext_image_get_pixel(MRtImage *image, int64_t x, int64_t y, uint8_t out[4]) {
    if (x < 0 || y < 0 || x >= image->width || y >= image->height) return false;
    size_t offset = ((size_t)y * (size_t)image->width + (size_t)x) * 4;
    for (int i = 0; i < 4; i++) out[i] = image->pixels[offset + (size_t)i];
    return true;
}

static bool m_rt_ext_image_set_pixel(MRtImage *image, int64_t x, int64_t y,
                                     int64_t r, int64_t g, int64_t b, int64_t a) {
    if (x < 0 || y < 0 || x >= image->width || y >= image->height) return false;
    size_t offset = ((size_t)y * (size_t)image->width + (size_t)x) * 4;
    image->pixels[offset] = m_rt_ext_clamp_byte(r);
    image->pixels[offset + 1] = m_rt_ext_clamp_byte(g);
    image->pixels[offset + 2] = m_rt_ext_clamp_byte(b);
    image->pixels[offset + 3] = m_rt_ext_clamp_byte(a);
    return true;
}

static void m_rt_ext_image_blit(MRtImage *dst, MRtImage *src, int64_t x, int64_t y) {
    for (int64_t oy = 0; oy < src->height; oy++) {
        int64_t dy = y + oy;
        if (dy < 0 || dy >= dst->height) continue;
        for (int64_t ox = 0; ox < src->width; ox++) {
            int64_t dx = x + ox;
            if (dx < 0 || dx >= dst->width) continue;
            size_t s = ((size_t)oy * (size_t)src->width + (size_t)ox) * 4;
            size_t d = ((size_t)dy * (size_t)dst->width + (size_t)dx) * 4;
            memcpy(&dst->pixels[d], &src->pixels[s], 4);
        }
    }
}

static bool m_rt_ext_image_crop(MRtImage *image, int64_t x, int64_t y, int64_t w, int64_t h,
                                MRtImage **out, MStr **error) {
    if (x < 0 || y < 0 || w <= 0 || h <= 0) {
        *error = m_text("crop needs a non-negative origin and a positive size");
        return false;
    }
    if (x + w > image->width || y + h > image->height) {
        char buffer[192];
        snprintf(buffer, sizeof buffer, "crop %" PRId64 "x%" PRId64 " at (%" PRId64 ", %" PRId64 ") leaves a %" PRId64 "x%" PRId64 " image",
                 w, h, x, y, image->width, image->height);
        *error = m_text(buffer);
        return false;
    }
    MRtImage *crop = NULL;
    if (!m_rt_ext_image_new(w, h, &crop, error)) return false;
    for (int64_t row = 0; row < h; row++) {
        size_t src = ((size_t)(y + row) * (size_t)image->width + (size_t)x) * 4;
        size_t dst = (size_t)row * (size_t)w * 4;
        memcpy(&crop->pixels[dst], &image->pixels[src], (size_t)w * 4);
    }
    *out = crop;
    return true;
}

static void m_rt_ext_image_flip_horizontal(MRtImage *image) {
    for (int64_t y = 0; y < image->height; y++) {
        for (int64_t x = 0; x < image->width / 2; x++) {
            size_t left = ((size_t)y * (size_t)image->width + (size_t)x) * 4;
            size_t right = ((size_t)y * (size_t)image->width + (size_t)(image->width - 1 - x)) * 4;
            for (int c = 0; c < 4; c++) {
                uint8_t t = image->pixels[left + (size_t)c];
                image->pixels[left + (size_t)c] = image->pixels[right + (size_t)c];
                image->pixels[right + (size_t)c] = t;
            }
        }
    }
}

static void m_rt_ext_image_flip_vertical(MRtImage *image) {
    size_t row = (size_t)image->width * 4;
    for (int64_t y = 0; y < image->height / 2; y++) {
        uint8_t *top = &image->pixels[(size_t)y * row];
        uint8_t *bottom = &image->pixels[(size_t)(image->height - 1 - y) * row];
        for (size_t i = 0; i < row; i++) {
            uint8_t t = top[i];
            top[i] = bottom[i];
            bottom[i] = t;
        }
    }
}

static void m_rt_ext_image_grayscale(MRtImage *image) {
    size_t count = (size_t)image->width * (size_t)image->height;
    for (size_t i = 0; i < count; i++) {
        uint32_t r = image->pixels[i * 4], g = image->pixels[i * 4 + 1], b = image->pixels[i * 4 + 2];
        uint8_t luma = (uint8_t)((r * 299 + g * 587 + b * 114 + 500) / 1000);
        image->pixels[i * 4] = luma;
        image->pixels[i * 4 + 1] = luma;
        image->pixels[i * 4 + 2] = luma;
    }
}

static void m_rt_ext_image_invert(MRtImage *image) {
    size_t count = (size_t)image->width * (size_t)image->height;
    for (size_t i = 0; i < count; i++) {
        image->pixels[i * 4] = (uint8_t)(255 - image->pixels[i * 4]);
        image->pixels[i * 4 + 1] = (uint8_t)(255 - image->pixels[i * 4 + 1]);
        image->pixels[i * 4 + 2] = (uint8_t)(255 - image->pixels[i * 4 + 2]);
    }
}

static MIntList m_rt_ext_image_to_rgba(MRtImage *image) {
    size_t count = (size_t)image->width * (size_t)image->height * 4;
    MIntList list;
    list.len = count;
    list.items = count ? (int64_t *)m_rt_data_alloc(count * sizeof(int64_t)) : NULL;
    for (size_t i = 0; i < count; i++) list.items[i] = image->pixels[i];
    return list;
}

static bool m_rt_ext_image_load(MStr *path, MRtImage **out, bool *not_found, MStr **error) {
    MRtIoError io;
    m_rt_io_clear(&io);
    MIntList bytes;
    if (!m_rt_fs_read_bytes(path, &bytes, &io)) {
        *not_found = io.kind == MR_RT_IO_NOT_FOUND;
        *error = io.message ? io.message : m_text("cannot read image file");
        return false;
    }
    bool bmp = path->len >= 4 && strcasecmp(path->data + path->len - 4, ".bmp") == 0;
    return bmp ? m_rt_ext_image_from_bmp(bytes, out, error)
               : m_rt_ext_image_from_ppm(bytes, out, error);
}

/* ------------------------------------------------------------------------ */
/* std.media: WAV                                                           */
/* ------------------------------------------------------------------------ */

static bool m_rt_ext_wav_encode(const double *samples, size_t count, int64_t sample_rate,
                                MIntList *out, MStr **error) {
    if (sample_rate <= 0) { *error = m_text("sample rate must be positive"); return false; }
    uint64_t byte_rate = (uint64_t)sample_rate * 2;
    if (byte_rate > UINT32_MAX) { *error = m_text("WAV byte rate is too large"); return false; }
    if (count > (size_t)((UINT32_MAX - 36) / 2)) { *error = m_text("WAV data is too large"); return false; }
    uint32_t data_size = (uint32_t)(count * 2);
    MBuf buf;
    memset(&buf, 0, sizeof(buf));
    m_buf_push(&buf, "RIFF", 4);
    m_rt_ext_put_u32le(&buf, (uint32_t)(36 + data_size));
    m_buf_push(&buf, "WAVE", 4);
    m_buf_push(&buf, "fmt ", 4);
    m_rt_ext_put_u32le(&buf, 16);
    m_rt_ext_put_u16le(&buf, 1);
    m_rt_ext_put_u16le(&buf, 1);
    m_rt_ext_put_u32le(&buf, (uint32_t)sample_rate);
    m_rt_ext_put_u32le(&buf, (uint32_t)byte_rate);
    m_rt_ext_put_u16le(&buf, 2);
    m_rt_ext_put_u16le(&buf, 16);
    m_buf_push(&buf, "data", 4);
    m_rt_ext_put_u32le(&buf, data_size);
    for (size_t i = 0; i < count; i++) {
        double v = samples[i];
        if (v < -1.0) v = -1.0;
        if (v > 1.0) v = 1.0;
        int16_t sample = (int16_t)(v * 32767.0);
        m_rt_ext_put_u16le(&buf, (uint16_t)sample);
    }
    out->len = buf.len;
    out->items = buf.len ? (int64_t *)m_rt_data_alloc(buf.len * sizeof(int64_t)) : NULL;
    for (size_t i = 0; i < buf.len; i++) out->items[i] = (uint8_t)buf.data[i];
    return true;
}

static bool m_rt_ext_wav_decode(MIntList bytes, int64_t *sample_rate, int64_t *channels,
                                MIntList *samples, MStr **error) {
    uint8_t *data = NULL;
    size_t len = 0;
    if (!m_rt_ext_bytes_valid(bytes, &data, &len, error)) return false;
    if (len < 12) { *error = m_text("WAV file is too small"); free(data); return false; }
    if (memcmp(data, "RIFF", 4) != 0 || memcmp(data + 8, "WAVE", 4) != 0) {
        *error = m_text("not a RIFF/WAVE file"); free(data); return false;
    }
    size_t pos = 12;
    bool have_format = false;
    uint16_t audio_format = 0, chan = 0, bits = 0;
    uint32_t rate = 0;
    size_t data_body = 0, data_size = 0;
    bool have_data = false;
    while (pos + 8 <= len) {
        const uint8_t *id = data + pos;
        uint32_t size = m_rt_ext_get_u32le(data + pos + 4);
        size_t body = pos + 8;
        if (body + size > len) { *error = m_text("WAV chunk is truncated"); free(data); return false; }
        if (memcmp(id, "fmt ", 4) == 0) {
            if (size < 16) { *error = m_text("WAV fmt chunk is too small"); free(data); return false; }
            audio_format = m_rt_ext_get_u16le(data + body);
            chan = m_rt_ext_get_u16le(data + body + 2);
            rate = m_rt_ext_get_u32le(data + body + 4);
            bits = m_rt_ext_get_u16le(data + body + 14);
            have_format = true;
        } else if (memcmp(id, "data", 4) == 0) {
            data_body = body; data_size = size; have_data = true;
        }
        pos = body + size + (size & 1);
    }
    if (!have_format) { *error = m_text("WAV file has no fmt chunk"); free(data); return false; }
    if (audio_format != 1) {
        char buffer[128]; snprintf(buffer, sizeof buffer, "unsupported WAV audio format %u; expected PCM (1)", audio_format);
        *error = m_text(buffer); free(data); return false;
    }
    if (bits != 16) {
        char buffer[128]; snprintf(buffer, sizeof buffer, "unsupported WAV bit depth %u; expected 16", bits);
        *error = m_text(buffer); free(data); return false;
    }
    if (chan == 0 || chan > 8) {
        char buffer[128]; snprintf(buffer, sizeof buffer, "WAV channels must be between 1 and 8, found %u", chan);
        *error = m_text(buffer); free(data); return false;
    }
    if (rate == 0) { *error = m_text("WAV sample rate must be positive"); free(data); return false; }
    if (!have_data) { *error = m_text("WAV file has no data chunk"); free(data); return false; }
    if (data_size % ((size_t)chan * 2) != 0) {
        char buffer[128]; snprintf(buffer, sizeof buffer, "WAV data size %zu is not a multiple of the frame size %zu", data_size, (size_t)chan * 2);
        *error = m_text(buffer); free(data); return false;
    }
    *sample_rate = rate;
    *channels = chan;
    samples->len = data_size / 2;
    samples->items = samples->len ? (int64_t *)m_rt_data_alloc(samples->len * sizeof(int64_t)) : NULL;
    for (size_t i = 0; i < samples->len; i++) {
        int16_t value = (int16_t)m_rt_ext_get_u16le(data + data_body + i * 2);
        samples->items[i] = value;
    }
    free(data);
    return true;
}

/* ------------------------------------------------------------------------ */
/* std.db: in-memory JSON document store                                    */
/* ------------------------------------------------------------------------ */

typedef struct MRtDbTable {
    MStr *name;
    int64_t next_id;
    size_t len;
    size_t cap;
    int64_t *ids;
    MJson **docs;
} MRtDbTable;

typedef struct MRtDatabase {
    MRtDbTable *tables;
    size_t len;
    size_t cap;
    MStr *path;
} MRtDatabase;

static bool m_rt_ext_db_valid_name(MStr *name, MStr **error) {
    if (!name || name->len == 0) { *error = m_text("table name must not be empty"); return false; }
    unsigned char first = (unsigned char)name->data[0];
    if (!((first >= 'a' && first <= 'z') || (first >= 'A' && first <= 'Z') || first == '_')) {
        *error = m_concat(m_text("invalid table name `"), m_concat(name, m_text("`: start with an ASCII letter or `_`")));
        return false;
    }
    for (size_t i = 0; i < name->len; i++) {
        unsigned char c = (unsigned char)name->data[i];
        bool ok = (c >= 'a' && c <= 'z') || (c >= 'A' && c <= 'Z') || (c >= '0' && c <= '9') || c == '_' || c == '-';
        if (!ok) {
            *error = m_concat(m_text("invalid table name `"), m_concat(name, m_text("`: use only ASCII letters, digits, `_` or `-`")));
            return false;
        }
    }
    return true;
}

static MRtDatabase *m_rt_ext_db_new(void) {
    MRtDatabase *db = (MRtDatabase *)m_rt_data_alloc(sizeof(MRtDatabase));
    memset(db, 0, sizeof(*db));
    return db;
}

static MRtDbTable *m_rt_ext_db_find_table(MRtDatabase *db, MStr *name) {
    for (size_t i = 0; i < db->len; i++) {
        if (m_text_eq(db->tables[i].name, name)) return &db->tables[i];
    }
    return NULL;
}

static bool m_rt_ext_db_create_table(MRtDatabase *db, MStr *name, MStr **error) {
    if (!m_rt_ext_db_valid_name(name, error)) return false;
    if (m_rt_ext_db_find_table(db, name)) {
        *error = m_concat(m_text("table `"), m_concat(name, m_text("` already exists")));
        return false;
    }
    if (db->len == db->cap) {
        size_t cap = db->cap ? db->cap * 2 : 4;
        db->tables = (MRtDbTable *)m_rt_data_realloc(db->tables, cap * sizeof(MRtDbTable));
        db->cap = cap;
    }
    MRtDbTable *table = &db->tables[db->len++];
    memset(table, 0, sizeof(*table));
    table->name = name;
    table->next_id = 1;
    return true;
}

static bool m_rt_ext_db_drop_table(MRtDatabase *db, MStr *name, MStr **error) {
    for (size_t i = 0; i < db->len; i++) {
        if (m_text_eq(db->tables[i].name, name)) {
            for (size_t j = i; j + 1 < db->len; j++) db->tables[j] = db->tables[j + 1];
            db->len--;
            return true;
        }
    }
    *error = m_concat(m_text("no such table `"), m_concat(name, m_text("`")));
    return false;
}

static MStrList m_rt_ext_db_tables(MRtDatabase *db) {
    MStrList list = m_text_list(0, NULL);
    for (size_t i = 0; i < db->len; i++) {
        m_text_list_push_native(&list, db->tables[i].name);
    }
    return list;
}

static bool m_rt_ext_db_insert(MRtDatabase *db, MStr *name, MJson *document,
                               int64_t *id_out, MStr **error) {
    MRtDbTable *table = m_rt_ext_db_find_table(db, name);
    if (!table) {
        *error = m_concat(m_text("no such table `"), m_concat(name, m_text("`")));
        return false;
    }
    if (table->len == table->cap) {
        size_t cap = table->cap ? table->cap * 2 : 8;
        table->ids = (int64_t *)m_rt_data_realloc(table->ids, cap * sizeof(int64_t));
        table->docs = (MJson **)m_rt_data_realloc(table->docs, cap * sizeof(MJson *));
        table->cap = cap;
    }
    int64_t id = table->next_id++;
    table->ids[table->len] = id;
    table->docs[table->len] = m_rt_ext_json_copy(document);
    table->len++;
    *id_out = id;
    return true;
}

static bool m_rt_ext_db_get(MRtDatabase *db, MStr *name, int64_t id,
                            MJson **out, bool *found, MStr **error) {
    MRtDbTable *table = m_rt_ext_db_find_table(db, name);
    if (!table) {
        *error = m_concat(m_text("no such table `"), m_concat(name, m_text("`")));
        return false;
    }
    *found = false;
    for (size_t i = 0; i < table->len; i++) {
        if (table->ids[i] == id) {
            *found = true;
            *out = m_rt_ext_json_copy(table->docs[i]);
            break;
        }
    }
    return true;
}

static bool m_rt_ext_db_update(MRtDatabase *db, MStr *name, int64_t id, MJson *document,
                               bool *updated, MStr **error) {
    MRtDbTable *table = m_rt_ext_db_find_table(db, name);
    if (!table) {
        *error = m_concat(m_text("no such table `"), m_concat(name, m_text("`")));
        return false;
    }
    *updated = false;
    for (size_t i = 0; i < table->len; i++) {
        if (table->ids[i] == id) {
            table->docs[i] = m_rt_ext_json_copy(document);
            *updated = true;
            break;
        }
    }
    return true;
}

static bool m_rt_ext_db_delete(MRtDatabase *db, MStr *name, int64_t id,
                               bool *deleted, MStr **error) {
    MRtDbTable *table = m_rt_ext_db_find_table(db, name);
    if (!table) {
        *error = m_concat(m_text("no such table `"), m_concat(name, m_text("`")));
        return false;
    }
    *deleted = false;
    for (size_t i = 0; i < table->len; i++) {
        if (table->ids[i] == id) {
            for (size_t j = i; j + 1 < table->len; j++) {
                table->ids[j] = table->ids[j + 1];
                table->docs[j] = table->docs[j + 1];
            }
            table->len--;
            *deleted = true;
            break;
        }
    }
    return true;
}

static bool m_rt_ext_db_count(MRtDatabase *db, MStr *name, int64_t *count, MStr **error) {
    MRtDbTable *table = m_rt_ext_db_find_table(db, name);
    if (!table) {
        *error = m_concat(m_text("no such table `"), m_concat(name, m_text("`")));
        return false;
    }
    *count = (int64_t)table->len;
    return true;
}

static bool m_rt_ext_db_all(MRtDatabase *db, MStr *name, MJson **out, MStr **error) {
    MRtDbTable *table = m_rt_ext_db_find_table(db, name);
    if (!table) {
        *error = m_concat(m_text("no such table `"), m_concat(name, m_text("`")));
        return false;
    }
    MJson **items = table->len ? (MJson **)m_rt_data_alloc(table->len * sizeof(MJson *)) : NULL;
    for (size_t i = 0; i < table->len; i++) items[i] = m_rt_ext_json_copy(table->docs[i]);
    *out = m_rt_json_array(table->len, items);
    return true;
}

static bool m_rt_ext_db_ids(MRtDatabase *db, MStr *name, MIntList *out, MStr **error) {
    MRtDbTable *table = m_rt_ext_db_find_table(db, name);
    if (!table) {
        *error = m_concat(m_text("no such table `"), m_concat(name, m_text("`")));
        return false;
    }
    out->len = table->len;
    out->items = table->len ? (int64_t *)m_rt_data_alloc(table->len * sizeof(int64_t)) : NULL;
    for (size_t i = 0; i < table->len; i++) out->items[i] = table->ids[i];
    return true;
}

static MJson *m_rt_ext_db_to_json(MRtDatabase *db) {
    MJson **table_values = db->len ? (MJson **)m_rt_data_alloc(db->len * sizeof(MJson *)) : NULL;
    for (size_t i = 0; i < db->len; i++) {
        MRtDbTable *table = &db->tables[i];
        MJson **record_values = table->len ? (MJson **)m_rt_data_alloc(table->len * sizeof(MJson *)) : NULL;
        for (size_t r = 0; r < table->len; r++) {
            MRtJObjBuilder rb;
            m_rt_ext_jobj_init(&rb);
            m_rt_ext_jobj_push(&rb, "id", m_rt_json_int(table->ids[r]));
            m_rt_ext_jobj_push(&rb, "document", m_rt_ext_json_copy(table->docs[r]));
            record_values[r] = m_rt_ext_jobj_build(&rb);
        }
        MRtJObjBuilder tb;
        m_rt_ext_jobj_init(&tb);
        m_rt_ext_jobj_push(&tb, "name", m_rt_json_text(table->name));
        m_rt_ext_jobj_push(&tb, "next_id", m_rt_json_int(table->next_id));
        m_rt_ext_jobj_push(&tb, "records", m_rt_json_array(table->len, record_values));
        table_values[i] = m_rt_ext_jobj_build(&tb);
    }
    MRtJObjBuilder root;
    m_rt_ext_jobj_init(&root);
    m_rt_ext_jobj_push(&root, "tables", m_rt_json_array(db->len, table_values));
    return m_rt_ext_jobj_build(&root);
}

static bool m_rt_ext_db_from_json(MStr *text, MRtDatabase **out, MStr **error) {
    bool ok = false;
    MJson *root = m_rt_json_parse(text, &ok);
    if (!ok) { *error = m_text("invalid database: invalid JSON"); return false; }
    if (!root || root->kind != M_JSON_OBJECT) {
        *error = m_text("invalid database: the root must be a JSON object");
        return false;
    }
    MJson *tables_value = m_rt_ext_json_obj_get_c(root, "tables");
    if (!tables_value) { *error = m_text("invalid database: missing `tables` array"); return false; }
    if (tables_value->kind != M_JSON_ARRAY) { *error = m_text("invalid database: `tables` must be an array"); return false; }
    MRtDatabase *db = m_rt_ext_db_new();
    for (size_t i = 0; i < tables_value->array.len; i++) {
        MJson *table_json = tables_value->array.items[i];
        if (!table_json || table_json->kind != M_JSON_OBJECT) {
            *error = m_text("invalid database: each table must be an object");
            return false;
        }
        MStr *name = NULL;
        if (!m_rt_json_get_text_value(m_rt_ext_json_obj_get_c(table_json, "name"), &name)) {
            *error = m_text("invalid database: table `name` must be text");
            return false;
        }
        if (!m_rt_ext_db_create_table(db, name, error)) return false;
        int64_t next_id = 0;
        if (!m_rt_ext_json_i64_c(table_json, "next_id", &next_id)) {
            *error = m_text("invalid database: table is missing `next_id`");
            return false;
        }
        if (next_id < 1) {
            *error = m_text("invalid database: table needs `next_id` of at least 1");
            return false;
        }
        MJson *records = m_rt_ext_json_obj_get_c(table_json, "records");
        if (!records || records->kind != M_JSON_ARRAY) {
            *error = m_text("invalid database: records must be an array");
            return false;
        }
        MRtDbTable *table = m_rt_ext_db_find_table(db, name);
        table->next_id = next_id;
        int64_t max_id = 0;
        for (size_t r = 0; r < records->array.len; r++) {
            MJson *record = records->array.items[r];
            if (!record || record->kind != M_JSON_OBJECT) {
                *error = m_text("invalid database: each record must be an object");
                return false;
            }
            int64_t id = 0;
            if (!m_rt_ext_json_i64_c(record, "id", &id) || id < 1) {
                *error = m_text("invalid database: record id must be a positive integer");
                return false;
            }
            MJson *document = m_rt_ext_json_obj_get_c(record, "document");
            if (!document) {
                *error = m_text("invalid database: record is missing `document`");
                return false;
            }
            if (table->len == table->cap) {
                size_t cap = table->cap ? table->cap * 2 : 8;
                table->ids = (int64_t *)m_rt_data_realloc(table->ids, cap * sizeof(int64_t));
                table->docs = (MJson **)m_rt_data_realloc(table->docs, cap * sizeof(MJson *));
                table->cap = cap;
            }
            table->ids[table->len] = id;
            table->docs[table->len] = m_rt_ext_json_copy(document);
            table->len++;
            if (id > max_id) max_id = id;
        }
        if (next_id <= max_id) {
            *error = m_text("invalid database: `next_id` must be greater than every record id");
            return false;
        }
    }
    *out = db;
    return true;
}

static bool m_rt_ext_db_save(MRtDatabase *db, MStr **error) {
    if (!db->path) return true;
    MStr *text = m_rt_json_stringify_compact(m_rt_ext_db_to_json(db));
    MRtIoError io;
    m_rt_io_clear(&io);
    if (!m_rt_fs_write_text(db->path, text, &io)) {
        *error = io.message ? io.message : m_text("cannot write database file");
        return false;
    }
    return true;
}

static bool m_rt_ext_db_open(MStr *path, bool persistent, MRtDatabase **out, MStr **error) {
    MRtIoError io;
    m_rt_io_clear(&io);
    MStr *text = NULL;
    if (m_rt_fs_read_text(path, &text, &io)) {
        if (!m_rt_ext_db_from_json(text, out, error)) return false;
    } else if (io.kind == MR_RT_IO_NOT_FOUND) {
        *out = m_rt_ext_db_new();
    } else {
        *error = io.message ? io.message : m_text("cannot read database file");
        return false;
    }
    if (persistent) (*out)->path = path;
    return true;
}
