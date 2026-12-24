/* Morrow native runtime: maps, sets, deques and iterator storage.
 * Generic byte-blob containers with codegen-provided hash/equality callbacks.
 * All symbols are static and prefixed m_rt_ such that they can be
 * concatenated after runtime/core.c. */

typedef size_t (*MRtHashFn)(const void *key);
typedef bool (*MRtEqFn)(const void *left, const void *right);

typedef struct {
    size_t len;
    size_t cap;
    size_t key_size;
    size_t value_size;
    unsigned char *keys;
    unsigned char *values;
    MRtHashFn hash;
    MRtEqFn eq;
} MRtMap;

static MRtMap *m_rt_map_new(size_t key_size, size_t value_size, MRtHashFn hash, MRtEqFn eq) {
    MRtMap *map = (MRtMap *)calloc(1, sizeof(MRtMap));
    if (!map) { fputs("morrow: out of memory\n", stderr); exit(1); }
    map->key_size = key_size ? key_size : 1;
    map->value_size = value_size ? value_size : 1;
    map->hash = hash;
    map->eq = eq;
    return map;
}

static size_t m_rt_map_find(const MRtMap *map, const void *key) {
    if (!map) return SIZE_MAX;
    for (size_t i = 0; i < map->len; i++) {
        const void *candidate = map->keys + i * map->key_size;
        if (map->eq ? map->eq(candidate, key) : memcmp(candidate, key, map->key_size) == 0) return i;
    }
    return SIZE_MAX;
}

static void m_rt_map_grow(MRtMap *map) {
    if (map->len < map->cap) return;
    size_t cap = map->cap ? map->cap * 2 : 8;
    unsigned char *keys = (unsigned char *)realloc(map->keys, cap * map->key_size);
    unsigned char *values = (unsigned char *)realloc(map->values, cap * map->value_size);
    if (!keys || !values) { fputs("morrow: out of memory\n", stderr); exit(1); }
    map->keys = keys;
    map->values = values;
    map->cap = cap;
}

static bool m_rt_map_get(const MRtMap *map, const void *key, void *out) {
    size_t index = m_rt_map_find(map, key);
    if (index == SIZE_MAX) return false;
    if (out) memcpy(out, map->values + index * map->value_size, map->value_size);
    return true;
}

static void m_rt_map_set(MRtMap *map, const void *key, const void *value) {
    size_t index = m_rt_map_find(map, key);
    if (index != SIZE_MAX) {
        memcpy(map->values + index * map->value_size, value, map->value_size);
        return;
    }
    m_rt_map_grow(map);
    memcpy(map->keys + map->len * map->key_size, key, map->key_size);
    memcpy(map->values + map->len * map->value_size, value, map->value_size);
    map->len++;
}

static bool m_rt_map_remove(MRtMap *map, const void *key) {
    if (!map) return false;
    size_t index = m_rt_map_find(map, key);
    if (index == SIZE_MAX) return false;
    size_t tail = map->len - index - 1;
    if (tail > 0) {
        memmove(map->keys + index * map->key_size, map->keys + (index + 1) * map->key_size, tail * map->key_size);
        memmove(map->values + index * map->value_size, map->values + (index + 1) * map->value_size, tail * map->value_size);
    }
    map->len--;
    return true;
}

static void m_rt_map_clear(MRtMap *map) { if (map) map->len = 0; }
static int64_t m_rt_map_len(const MRtMap *map) { return map ? (int64_t)map->len : 0; }
static const void *m_rt_map_key_at(const MRtMap *map, size_t index) {
    if (!map || index >= map->len) return NULL;
    return map->keys + index * map->key_size;
}
static const void *m_rt_map_value_at(const MRtMap *map, size_t index) {
    if (!map || index >= map->len) return NULL;
    return map->values + index * map->value_size;
}

typedef struct {
    size_t len;
    size_t cap;
    size_t item_size;
    unsigned char *items;
    MRtHashFn hash;
    MRtEqFn eq;
} MRtSet;

static MRtSet *m_rt_set_new(size_t item_size, MRtHashFn hash, MRtEqFn eq) {
    MRtSet *set = (MRtSet *)calloc(1, sizeof(MRtSet));
    if (!set) { fputs("morrow: out of memory\n", stderr); exit(1); }
    set->item_size = item_size ? item_size : 1;
    set->hash = hash;
    set->eq = eq;
    return set;
}
static size_t m_rt_set_find(const MRtSet *set, const void *item) {
    if (!set) return SIZE_MAX;
    for (size_t i = 0; i < set->len; i++) {
        const void *candidate = set->items + i * set->item_size;
        if (set->eq ? set->eq(candidate, item) : memcmp(candidate, item, set->item_size) == 0) return i;
    }
    return SIZE_MAX;
}
static bool m_rt_set_contains(const MRtSet *set, const void *item) { return m_rt_set_find(set, item) != SIZE_MAX; }
static bool m_rt_set_add(MRtSet *set, const void *item) {
    if (m_rt_set_contains(set, item)) return false;
    if (set->len >= set->cap) {
        size_t cap = set->cap ? set->cap * 2 : 8;
        unsigned char *items = (unsigned char *)realloc(set->items, cap * set->item_size);
        if (!items) { fputs("morrow: out of memory\n", stderr); exit(1); }
        set->items = items;
        set->cap = cap;
    }
    memcpy(set->items + set->len * set->item_size, item, set->item_size);
    set->len++;
    return true;
}
static bool m_rt_set_remove(MRtSet *set, const void *item) {
    size_t index = m_rt_set_find(set, item);
    if (index == SIZE_MAX) return false;
    size_t tail = set->len - index - 1;
    if (tail > 0) memmove(set->items + index * set->item_size, set->items + (index + 1) * set->item_size, tail * set->item_size);
    set->len--;
    return true;
}
static void m_rt_set_clear(MRtSet *set) { if (set) set->len = 0; }
static int64_t m_rt_set_len(const MRtSet *set) { return set ? (int64_t)set->len : 0; }
static const void *m_rt_set_item_at(const MRtSet *set, size_t index) {
    if (!set || index >= set->len) return NULL;
    return set->items + index * set->item_size;
}

typedef struct {
    size_t len;
    size_t cap;
    size_t item_size;
    unsigned char *items;
} MRtDeque;

static MRtDeque *m_rt_deque_new(size_t item_size) {
    MRtDeque *deque = (MRtDeque *)calloc(1, sizeof(MRtDeque));
    if (!deque) { fputs("morrow: out of memory\n", stderr); exit(1); }
    deque->item_size = item_size ? item_size : 1;
    return deque;
}
static void m_rt_deque_grow(MRtDeque *deque) {
    if (deque->len < deque->cap) return;
    size_t cap = deque->cap ? deque->cap * 2 : 8;
    unsigned char *items = (unsigned char *)realloc(deque->items, cap * deque->item_size);
    if (!items) { fputs("morrow: out of memory\n", stderr); exit(1); }
    deque->items = items;
    deque->cap = cap;
}
static void m_rt_deque_push_back(MRtDeque *deque, const void *item) {
    m_rt_deque_grow(deque);
    memcpy(deque->items + deque->len * deque->item_size, item, deque->item_size);
    deque->len++;
}
static void m_rt_deque_push_front(MRtDeque *deque, const void *item) {
    m_rt_deque_grow(deque);
    if (deque->len > 0) memmove(deque->items + deque->item_size, deque->items, deque->len * deque->item_size);
    memcpy(deque->items, item, deque->item_size);
    deque->len++;
}
static bool m_rt_deque_pop_front(MRtDeque *deque, void *out) {
    if (!deque || deque->len == 0) return false;
    if (out) memcpy(out, deque->items, deque->item_size);
    size_t tail = deque->len - 1;
    if (tail > 0) memmove(deque->items, deque->items + deque->item_size, tail * deque->item_size);
    deque->len--;
    return true;
}
static bool m_rt_deque_pop_back(MRtDeque *deque, void *out) {
    if (!deque || deque->len == 0) return false;
    deque->len--;
    if (out) memcpy(out, deque->items + deque->len * deque->item_size, deque->item_size);
    return true;
}
static bool m_rt_deque_get(const MRtDeque *deque, size_t index, void *out) {
    if (!deque || index >= deque->len) return false;
    if (out) memcpy(out, deque->items + index * deque->item_size, deque->item_size);
    return true;
}
static void m_rt_deque_clear(MRtDeque *deque) { if (deque) deque->len = 0; }
static int64_t m_rt_deque_len(const MRtDeque *deque) { return deque ? (int64_t)deque->len : 0; }
static const void *m_rt_deque_at(const MRtDeque *deque, size_t index) {
    if (!deque || index >= deque->len) return NULL;
    return deque->items + index * deque->item_size;
}

typedef struct {
    size_t len;
    size_t cap;
    size_t item_size;
    unsigned char *items;
    size_t cursor;
} MRtIter;

static MRtIter *m_rt_iter_new(size_t item_size) {
    MRtIter *iter = (MRtIter *)calloc(1, sizeof(MRtIter));
    if (!iter) { fputs("morrow: out of memory\n", stderr); exit(1); }
    iter->item_size = item_size ? item_size : 1;
    return iter;
}
static void m_rt_iter_push(MRtIter *iter, const void *item) {
    if (iter->len >= iter->cap) {
        size_t cap = iter->cap ? iter->cap * 2 : 8;
        unsigned char *items = (unsigned char *)realloc(iter->items, cap * iter->item_size);
        if (!items) { fputs("morrow: out of memory\n", stderr); exit(1); }
        iter->items = items;
        iter->cap = cap;
    }
    memcpy(iter->items + iter->len * iter->item_size, item, iter->item_size);
    iter->len++;
}
static bool m_rt_iter_next(MRtIter *iter, void *out) {
    if (!iter || iter->cursor >= iter->len) return false;
    if (out) memcpy(out, iter->items + iter->cursor * iter->item_size, iter->item_size);
    iter->cursor++;
    return true;
}
static bool m_rt_iter_peek(MRtIter *iter, void *out) {
    if (!iter || iter->cursor >= iter->len) return false;
    if (out) memcpy(out, iter->items + iter->cursor * iter->item_size, iter->item_size);
    return true;
}
static int64_t m_rt_iter_remaining(const MRtIter *iter) {
    if (!iter || iter->cursor >= iter->len) return 0;
    return (int64_t)(iter->len - iter->cursor);
}
static void m_rt_iter_reset(MRtIter *iter) { if (iter) iter->cursor = 0; }
static const void *m_rt_iter_item_at(const MRtIter *iter, size_t index) {
    if (!iter || index >= iter->len) return NULL;
    return iter->items + index * iter->item_size;
}
