/* Morrow native runtime: std.crypto helpers.
 *
 * Mirrors crates/morrow-interpreter/src/crypto_impl.rs: FIPS 180-4 SHA-1,
 * SHA-256 and SHA-512, RFC 2104 HMAC-SHA-256, IEEE 802.3 CRC-32, lower-case
 * hexadecimal encoding with strict decoding, constant-time comparison and
 * secure random bytes from /dev/urandom. All functions are static and
 * prefixed so they can be concatenated after runtime/core.c.
 */

static void m_rt_crypto_u32_be(uint8_t *out, uint32_t value) {
    out[0] = (uint8_t)(value >> 24);
    out[1] = (uint8_t)(value >> 16);
    out[2] = (uint8_t)(value >> 8);
    out[3] = (uint8_t)value;
}

static void m_rt_crypto_u64_be(uint8_t *out, uint64_t value) {
    out[0] = (uint8_t)(value >> 56);
    out[1] = (uint8_t)(value >> 48);
    out[2] = (uint8_t)(value >> 40);
    out[3] = (uint8_t)(value >> 32);
    out[4] = (uint8_t)(value >> 24);
    out[5] = (uint8_t)(value >> 16);
    out[6] = (uint8_t)(value >> 8);
    out[7] = (uint8_t)value;
}

static uint32_t m_rt_crypto_u32_load(const uint8_t *data) {
    return ((uint32_t)data[0] << 24) | ((uint32_t)data[1] << 16) |
           ((uint32_t)data[2] << 8) | (uint32_t)data[3];
}

static uint64_t m_rt_crypto_u64_load(const uint8_t *data) {
    return ((uint64_t)data[0] << 56) | ((uint64_t)data[1] << 48) |
           ((uint64_t)data[2] << 40) | ((uint64_t)data[3] << 32) |
           ((uint64_t)data[4] << 24) | ((uint64_t)data[5] << 16) |
           ((uint64_t)data[6] << 8) | (uint64_t)data[7];
}

static uint32_t m_rt_crypto_rotl32(uint32_t value, unsigned bits) {
    return (value << bits) | (value >> (32u - bits));
}

static uint32_t m_rt_crypto_rotr32(uint32_t value, unsigned bits) {
    return (value >> bits) | (value << (32u - bits));
}

static uint64_t m_rt_crypto_rotr64(uint64_t value, unsigned bits) {
    return (value >> bits) | (value << (64u - bits));
}

/* Build the padded message for SHA-1/SHA-256 (64-byte blocks, 64-bit length)
 * or SHA-512 (128-byte blocks, 128-bit length). The caller frees the buffer. */
static uint8_t *m_rt_crypto_pad(const uint8_t *bytes, size_t len, size_t block,
                                int length_is_64_bit, size_t *out_len) {
    size_t length_bytes = length_is_64_bit ? 8u : 16u;
    if (len > (SIZE_MAX - 256u)) {
        fputs("morrow: out of memory\n", stderr);
        exit(1);
    }
    size_t total = len + 1u + length_bytes;
    while (total % block != 0) total++;
    uint8_t *message = (uint8_t *)calloc(total, 1);
    if (!message) {
        fputs("morrow: out of memory\n", stderr);
        exit(1);
    }
    if (len) memcpy(message, bytes, len);
    message[len] = 0x80;
    /* The interpreter computes the bit length in u128; for buffers that can be
     * allocated in a process the 64-bit low part is exact unless len >= 2^61. */
    uint64_t low_bits = (uint64_t)len << 3;
    uint64_t high_bits = length_is_64_bit ? 0u : ((uint64_t)len >> 61);
    if (length_is_64_bit) {
        m_rt_crypto_u64_be(message + total - 8u, low_bits);
    } else {
        m_rt_crypto_u64_be(message + total - 16u, high_bits);
        m_rt_crypto_u64_be(message + total - 8u, low_bits);
    }
    *out_len = total;
    return message;
}

static void m_rt_crypto_sha1_raw(const uint8_t *bytes, size_t len, uint8_t out[20]) {
    uint32_t h0 = 0x67452301u;
    uint32_t h1 = 0xEFCDAB89u;
    uint32_t h2 = 0x98BADCFEu;
    uint32_t h3 = 0x10325476u;
    uint32_t h4 = 0xC3D2E1F0u;
    size_t total = 0;
    uint8_t *message = m_rt_crypto_pad(bytes, len, 64u, 1, &total);
    for (size_t offset = 0; offset < total; offset += 64u) {
        uint32_t w[80];
        const uint8_t *block = message + offset;
        for (size_t index = 0; index < 16; index++) {
            w[index] = m_rt_crypto_u32_load(block + index * 4u);
        }
        for (size_t index = 16; index < 80; index++) {
            w[index] = m_rt_crypto_rotl32(
                w[index - 3] ^ w[index - 8] ^ w[index - 14] ^ w[index - 16], 1);
        }
        uint32_t a = h0, b = h1, c = h2, d = h3, e = h4;
        for (size_t index = 0; index < 80; index++) {
            uint32_t f;
            uint32_t k;
            if (index <= 19) {
                f = (b & c) | ((~b) & d);
                k = 0x5A827999u;
            } else if (index <= 39) {
                f = b ^ c ^ d;
                k = 0x6ED9EBA1u;
            } else if (index <= 59) {
                f = (b & c) | (b & d) | (c & d);
                k = 0x8F1BBCDCu;
            } else {
                f = b ^ c ^ d;
                k = 0xCA62C1D6u;
            }
            uint32_t temp = m_rt_crypto_rotl32(a, 5) + f + e + k + w[index];
            e = d;
            d = c;
            c = m_rt_crypto_rotl32(b, 30);
            b = a;
            a = temp;
        }
        h0 += a;
        h1 += b;
        h2 += c;
        h3 += d;
        h4 += e;
    }
    free(message);
    m_rt_crypto_u32_be(out + 0, h0);
    m_rt_crypto_u32_be(out + 4, h1);
    m_rt_crypto_u32_be(out + 8, h2);
    m_rt_crypto_u32_be(out + 12, h3);
    m_rt_crypto_u32_be(out + 16, h4);
}

static void m_rt_crypto_sha256_raw(const uint8_t *bytes, size_t len, uint8_t out[32]) {
    static const uint32_t k[64] = {
        0x428a2f98u, 0x71374491u, 0xb5c0fbcfu, 0xe9b5dba5u, 0x3956c25bu,
        0x59f111f1u, 0x923f82a4u, 0xab1c5ed5u, 0xd807aa98u, 0x12835b01u,
        0x243185beu, 0x550c7dc3u, 0x72be5d74u, 0x80deb1feu, 0x9bdc06a7u,
        0xc19bf174u, 0xe49b69c1u, 0xefbe4786u, 0x0fc19dc6u, 0x240ca1ccu,
        0x2de92c6fu, 0x4a7484aau, 0x5cb0a9dcu, 0x76f988dau, 0x983e5152u,
        0xa831c66du, 0xb00327c8u, 0xbf597fc7u, 0xc6e00bf3u, 0xd5a79147u,
        0x06ca6351u, 0x14292967u, 0x27b70a85u, 0x2e1b2138u, 0x4d2c6dfcu,
        0x53380d13u, 0x650a7354u, 0x766a0abbu, 0x81c2c92eu, 0x92722c85u,
        0xa2bfe8a1u, 0xa81a664bu, 0xc24b8b70u, 0xc76c51a3u, 0xd192e819u,
        0xd6990624u, 0xf40e3585u, 0x106aa070u, 0x19a4c116u, 0x1e376c08u,
        0x2748774cu, 0x34b0bcb5u, 0x391c0cb3u, 0x4ed8aa4au, 0x5b9cca4fu,
        0x682e6ff3u, 0x748f82eeu, 0x78a5636fu, 0x84c87814u, 0x8cc70208u,
        0x90befffau, 0xa4506cebu, 0xbef9a3f7u, 0xc67178f2u,
    };
    uint32_t h[8] = {
        0x6a09e667u, 0xbb67ae85u, 0x3c6ef372u, 0xa54ff53au,
        0x510e527fu, 0x9b05688cu, 0x1f83d9abu, 0x5be0cd19u,
    };
    size_t total = 0;
    uint8_t *message = m_rt_crypto_pad(bytes, len, 64u, 1, &total);
    for (size_t offset = 0; offset < total; offset += 64u) {
        uint32_t w[64];
        const uint8_t *block = message + offset;
        for (size_t index = 0; index < 16; index++) {
            w[index] = m_rt_crypto_u32_load(block + index * 4u);
        }
        for (size_t index = 16; index < 64; index++) {
            uint32_t s0 = m_rt_crypto_rotr32(w[index - 15], 7) ^
                          m_rt_crypto_rotr32(w[index - 15], 18) ^
                          (w[index - 15] >> 3);
            uint32_t s1 = m_rt_crypto_rotr32(w[index - 2], 17) ^
                          m_rt_crypto_rotr32(w[index - 2], 19) ^
                          (w[index - 2] >> 10);
            w[index] = w[index - 16] + s0 + w[index - 7] + s1;
        }
        uint32_t v[8];
        memcpy(v, h, sizeof(v));
        for (size_t index = 0; index < 64; index++) {
            uint32_t s1 = m_rt_crypto_rotr32(v[4], 6) ^ m_rt_crypto_rotr32(v[4], 11) ^
                          m_rt_crypto_rotr32(v[4], 25);
            uint32_t ch = (v[4] & v[5]) ^ ((~v[4]) & v[6]);
            uint32_t temp1 = v[7] + s1 + ch + k[index] + w[index];
            uint32_t s0 = m_rt_crypto_rotr32(v[0], 2) ^ m_rt_crypto_rotr32(v[0], 13) ^
                          m_rt_crypto_rotr32(v[0], 22);
            uint32_t maj = (v[0] & v[1]) ^ (v[0] & v[2]) ^ (v[1] & v[2]);
            uint32_t temp2 = s0 + maj;
            v[7] = v[6];
            v[6] = v[5];
            v[5] = v[4];
            v[4] = v[3] + temp1;
            v[3] = v[2];
            v[2] = v[1];
            v[1] = v[0];
            v[0] = temp1 + temp2;
        }
        for (size_t index = 0; index < 8; index++) h[index] += v[index];
    }
    free(message);
    for (size_t index = 0; index < 8; index++) {
        m_rt_crypto_u32_be(out + index * 4u, h[index]);
    }
}

static void m_rt_crypto_sha512_raw(const uint8_t *bytes, size_t len, uint8_t out[64]) {
    static const uint64_t k[80] = {
        UINT64_C(0x428a2f98d728ae22), UINT64_C(0x7137449123ef65cd),
        UINT64_C(0xb5c0fbcfec4d3b2f), UINT64_C(0xe9b5dba58189dbbc),
        UINT64_C(0x3956c25bf348b538), UINT64_C(0x59f111f1b605d019),
        UINT64_C(0x923f82a4af194f9b), UINT64_C(0xab1c5ed5da6d8118),
        UINT64_C(0xd807aa98a3030242), UINT64_C(0x12835b0145706fbe),
        UINT64_C(0x243185be4ee4b28c), UINT64_C(0x550c7dc3d5ffb4e2),
        UINT64_C(0x72be5d74f27b896f), UINT64_C(0x80deb1fe3b1696b1),
        UINT64_C(0x9bdc06a725c71235), UINT64_C(0xc19bf174cf692694),
        UINT64_C(0xe49b69c19ef14ad2), UINT64_C(0xefbe4786384f25e3),
        UINT64_C(0x0fc19dc68b8cd5b5), UINT64_C(0x240ca1cc77ac9c65),
        UINT64_C(0x2de92c6f592b0275), UINT64_C(0x4a7484aa6ea6e483),
        UINT64_C(0x5cb0a9dcbd41fbd4), UINT64_C(0x76f988da831153b5),
        UINT64_C(0x983e5152ee66dfab), UINT64_C(0xa831c66d2db43210),
        UINT64_C(0xb00327c898fb213f), UINT64_C(0xbf597fc7beef0ee4),
        UINT64_C(0xc6e00bf33da88fc2), UINT64_C(0xd5a79147930aa725),
        UINT64_C(0x06ca6351e003826f), UINT64_C(0x142929670a0e6e70),
        UINT64_C(0x27b70a8546d22ffc), UINT64_C(0x2e1b21385c26c926),
        UINT64_C(0x4d2c6dfc5ac42aed), UINT64_C(0x53380d139d95b3df),
        UINT64_C(0x650a73548baf63de), UINT64_C(0x766a0abb3c77b2a8),
        UINT64_C(0x81c2c92e47edaee6), UINT64_C(0x92722c851482353b),
        UINT64_C(0xa2bfe8a14cf10364), UINT64_C(0xa81a664bbc423001),
        UINT64_C(0xc24b8b70d0f89791), UINT64_C(0xc76c51a30654be30),
        UINT64_C(0xd192e819d6ef5218), UINT64_C(0xd69906245565a910),
        UINT64_C(0xf40e35855771202a), UINT64_C(0x106aa07032bbd1b8),
        UINT64_C(0x19a4c116b8d2d0c8), UINT64_C(0x1e376c085141ab53),
        UINT64_C(0x2748774cdf8eeb99), UINT64_C(0x34b0bcb5e19b48a8),
        UINT64_C(0x391c0cb3c5c95a63), UINT64_C(0x4ed8aa4ae3418acb),
        UINT64_C(0x5b9cca4f7763e373), UINT64_C(0x682e6ff3d6b2b8a3),
        UINT64_C(0x748f82ee5defb2fc), UINT64_C(0x78a5636f43172f60),
        UINT64_C(0x84c87814a1f0ab72), UINT64_C(0x8cc702081a6439ec),
        UINT64_C(0x90befffa23631e28), UINT64_C(0xa4506cebde82bde9),
        UINT64_C(0xbef9a3f7b2c67915), UINT64_C(0xc67178f2e372532b),
        UINT64_C(0xca273eceea26619c), UINT64_C(0xd186b8c721c0c207),
        UINT64_C(0xeada7dd6cde0eb1e), UINT64_C(0xf57d4f7fee6ed178),
        UINT64_C(0x06f067aa72176fba), UINT64_C(0x0a637dc5a2c898a6),
        UINT64_C(0x113f9804bef90dae), UINT64_C(0x1b710b35131c471b),
        UINT64_C(0x28db77f523047d84), UINT64_C(0x32caab7b40c72493),
        UINT64_C(0x3c9ebe0a15c9bebc), UINT64_C(0x431d67c49c100d4c),
        UINT64_C(0x4cc5d4becb3e42b6), UINT64_C(0x597f299cfc657e2a),
        UINT64_C(0x5fcb6fab3ad6faec), UINT64_C(0x6c44198c4a475817),
    };
    uint64_t h[8] = {
        UINT64_C(0x6a09e667f3bcc908), UINT64_C(0xbb67ae8584caa73b),
        UINT64_C(0x3c6ef372fe94f82b), UINT64_C(0xa54ff53a5f1d36f1),
        UINT64_C(0x510e527fade682d1), UINT64_C(0x9b05688c2b3e6c1f),
        UINT64_C(0x1f83d9abfb41bd6b), UINT64_C(0x5be0cd19137e2179),
    };
    size_t total = 0;
    uint8_t *message = m_rt_crypto_pad(bytes, len, 128u, 0, &total);
    for (size_t offset = 0; offset < total; offset += 128u) {
        uint64_t w[80];
        const uint8_t *block = message + offset;
        for (size_t index = 0; index < 16; index++) {
            w[index] = m_rt_crypto_u64_load(block + index * 8u);
        }
        for (size_t index = 16; index < 80; index++) {
            uint64_t s0 = m_rt_crypto_rotr64(w[index - 15], 1) ^
                          m_rt_crypto_rotr64(w[index - 15], 8) ^
                          (w[index - 15] >> 7);
            uint64_t s1 = m_rt_crypto_rotr64(w[index - 2], 19) ^
                          m_rt_crypto_rotr64(w[index - 2], 61) ^
                          (w[index - 2] >> 6);
            w[index] = w[index - 16] + s0 + w[index - 7] + s1;
        }
        uint64_t v[8];
        memcpy(v, h, sizeof(v));
        for (size_t index = 0; index < 80; index++) {
            uint64_t s1 = m_rt_crypto_rotr64(v[4], 14) ^ m_rt_crypto_rotr64(v[4], 18) ^
                          m_rt_crypto_rotr64(v[4], 41);
            uint64_t ch = (v[4] & v[5]) ^ ((~v[4]) & v[6]);
            uint64_t temp1 = v[7] + s1 + ch + k[index] + w[index];
            uint64_t s0 = m_rt_crypto_rotr64(v[0], 28) ^ m_rt_crypto_rotr64(v[0], 34) ^
                          m_rt_crypto_rotr64(v[0], 39);
            uint64_t maj = (v[0] & v[1]) ^ (v[0] & v[2]) ^ (v[1] & v[2]);
            uint64_t temp2 = s0 + maj;
            v[7] = v[6];
            v[6] = v[5];
            v[5] = v[4];
            v[4] = v[3] + temp1;
            v[3] = v[2];
            v[2] = v[1];
            v[1] = v[0];
            v[0] = temp1 + temp2;
        }
        for (size_t index = 0; index < 8; index++) h[index] += v[index];
    }
    free(message);
    for (size_t index = 0; index < 8; index++) {
        m_rt_crypto_u64_be(out + index * 8u, h[index]);
    }
}

static MStr *m_rt_crypto_hex_bytes(const uint8_t *bytes, size_t len) {
    static const char digits[] = "0123456789abcdef";
    MBuf out = {0};
    for (size_t index = 0; index < len; index++) {
        char pair[2];
        pair[0] = digits[(bytes[index] >> 4) & 0x0f];
        pair[1] = digits[bytes[index] & 0x0f];
        m_buf_push(&out, pair, 2);
    }
    return m_buf_text(&out);
}

/* Turn an MIntList of byte values into a temporary byte buffer. Caller frees. */
static uint8_t *m_rt_crypto_bytes_from_list(MIntList list, size_t *out_len) {
    uint8_t *bytes = NULL;
    *out_len = list.len;
    if (list.len) {
        bytes = (uint8_t *)malloc(list.len);
        if (!bytes) {
            fputs("morrow: out of memory\n", stderr);
            exit(1);
        }
        for (size_t index = 0; index < list.len; index++) {
            bytes[index] = (uint8_t)(list.items[index] & 0xff);
        }
    }
    return bytes;
}

static MIntList m_rt_crypto_list_from_bytes(const uint8_t *bytes, size_t len) {
    MIntList list;
    list.len = len;
    list.items = NULL;
    if (len) {
        list.items = (int64_t *)malloc(len * sizeof(int64_t));
        if (!list.items) {
            fputs("morrow: out of memory\n", stderr);
            exit(1);
        }
        for (size_t index = 0; index < len; index++) {
            list.items[index] = (int64_t)bytes[index];
        }
    }
    return list;
}

static MStr *m_rt_sha1(MStr *text) {
    uint8_t digest[20];
    m_rt_crypto_sha1_raw((const uint8_t *)text->data, text->len, digest);
    return m_rt_crypto_hex_bytes(digest, sizeof digest);
}

static MStr *m_rt_sha256(MStr *text) {
    uint8_t digest[32];
    m_rt_crypto_sha256_raw((const uint8_t *)text->data, text->len, digest);
    return m_rt_crypto_hex_bytes(digest, sizeof digest);
}

static MStr *m_rt_sha512(MStr *text) {
    uint8_t digest[64];
    m_rt_crypto_sha512_raw((const uint8_t *)text->data, text->len, digest);
    return m_rt_crypto_hex_bytes(digest, sizeof digest);
}

static MStr *m_rt_sha1_bytes(MIntList bytes) {
    size_t len = 0;
    uint8_t *raw = m_rt_crypto_bytes_from_list(bytes, &len);
    uint8_t digest[20];
    m_rt_crypto_sha1_raw(raw, len, digest);
    free(raw);
    return m_rt_crypto_hex_bytes(digest, sizeof digest);
}

static MStr *m_rt_sha256_bytes(MIntList bytes) {
    size_t len = 0;
    uint8_t *raw = m_rt_crypto_bytes_from_list(bytes, &len);
    uint8_t digest[32];
    m_rt_crypto_sha256_raw(raw, len, digest);
    free(raw);
    return m_rt_crypto_hex_bytes(digest, sizeof digest);
}

static MStr *m_rt_sha512_bytes(MIntList bytes) {
    size_t len = 0;
    uint8_t *raw = m_rt_crypto_bytes_from_list(bytes, &len);
    uint8_t digest[64];
    m_rt_crypto_sha512_raw(raw, len, digest);
    free(raw);
    return m_rt_crypto_hex_bytes(digest, sizeof digest);
}

static void m_rt_crypto_hmac_sha256_raw(const uint8_t *key, size_t key_len,
                                        const uint8_t *message, size_t message_len,
                                        uint8_t out[32]) {
    const size_t block = 64u;
    uint8_t padded[64];
    memset(padded, 0, sizeof padded);
    if (key_len > block) {
        m_rt_crypto_sha256_raw(key, key_len, padded);
    } else if (key_len) {
        memcpy(padded, key, key_len);
    }
    uint8_t *inner = (uint8_t *)malloc(block + message_len);
    uint8_t outer[64 + 32];
    if (!inner) {
        fputs("morrow: out of memory\n", stderr);
        exit(1);
    }
    for (size_t index = 0; index < block; index++) {
        inner[index] = (uint8_t)(padded[index] ^ 0x36);
        outer[index] = (uint8_t)(padded[index] ^ 0x5c);
    }
    if (message_len) memcpy(inner + block, message, message_len);
    m_rt_crypto_sha256_raw(inner, block + message_len, outer + block);
    free(inner);
    m_rt_crypto_sha256_raw(outer, sizeof outer, out);
}

static MStr *m_rt_hmac_sha256(MStr *key, MStr *message) {
    uint8_t digest[32];
    m_rt_crypto_hmac_sha256_raw((const uint8_t *)key->data, key->len,
                                (const uint8_t *)message->data, message->len, digest);
    return m_rt_crypto_hex_bytes(digest, sizeof digest);
}

static MStr *m_rt_hmac_sha256_bytes(MIntList key, MIntList message) {
    size_t key_len = 0;
    size_t message_len = 0;
    uint8_t *key_raw = m_rt_crypto_bytes_from_list(key, &key_len);
    uint8_t *message_raw = m_rt_crypto_bytes_from_list(message, &message_len);
    uint8_t digest[32];
    m_rt_crypto_hmac_sha256_raw(key_raw, key_len, message_raw, message_len, digest);
    free(key_raw);
    free(message_raw);
    return m_rt_crypto_hex_bytes(digest, sizeof digest);
}

static uint32_t m_rt_crypto_crc32_raw(const uint8_t *bytes, size_t len) {
    uint32_t crc = 0xFFFFFFFFu;
    for (size_t index = 0; index < len; index++) {
        crc ^= (uint32_t)bytes[index];
        for (int bit = 0; bit < 8; bit++) {
            uint32_t mask = (uint32_t)(-(int32_t)(crc & 1u));
            crc = (crc >> 1) ^ (0xEDB88320u & mask);
        }
    }
    return ~crc;
}

static int64_t m_rt_crc32(MIntList bytes) {
    size_t len = 0;
    uint8_t *raw = m_rt_crypto_bytes_from_list(bytes, &len);
    uint32_t crc = m_rt_crypto_crc32_raw(raw, len);
    free(raw);
    return (int64_t)crc;
}

static int64_t m_rt_crc32_text(MStr *text) {
    return (int64_t)m_rt_crypto_crc32_raw((const uint8_t *)text->data, text->len);
}

static MStr *m_rt_crypto_hex_encode(MStr *text) {
    return m_rt_crypto_hex_bytes((const uint8_t *)text->data, text->len);
}

/* Trim ASCII whitespace like str::trim for hexadecimal text. */
static MStr *m_rt_crypto_trim(MStr *text) {
    size_t start = 0;
    size_t end = text->len;
    while (start < end) {
        unsigned char c = (unsigned char)text->data[start];
        if (c == ' ' || c == '\t' || c == '\n' || c == '\r' || c == '\x0b' || c == '\x0c') {
            start++;
        } else {
            break;
        }
    }
    while (end > start) {
        unsigned char c = (unsigned char)text->data[end - 1];
        if (c == ' ' || c == '\t' || c == '\n' || c == '\r' || c == '\x0b' || c == '\x0c') {
            end--;
        } else {
            break;
        }
    }
    return m_text_n(text->data + start, end - start);
}

static int m_rt_crypto_hex_digit(unsigned char byte) {
    if (byte >= '0' && byte <= '9') return (int)(byte - '0');
    if (byte >= 'a' && byte <= 'f') return (int)(byte - 'a' + 10);
    if (byte >= 'A' && byte <= 'F') return (int)(byte - 'A' + 10);
    return -1;
}

/* Decode hexadecimal text into an MIntList of bytes. Returns true on success;
 * on failure *error receives a message matching crypto_impl::hex_decode. */
static bool m_rt_crypto_hex_decode(MStr *text, MIntList *out, MStr **error) {
    MStr *trimmed = m_rt_crypto_trim(text);
    if (trimmed->len % 2 != 0) {
        if (error) *error = m_text("hex text must have an even number of characters");
        return false;
    }
    size_t count = trimmed->len / 2;
    uint8_t *bytes = NULL;
    if (count) {
        bytes = (uint8_t *)malloc(count);
        if (!bytes) {
            fputs("morrow: out of memory\n", stderr);
            exit(1);
        }
    }
    for (size_t index = 0; index < count; index++) {
        unsigned char high_byte = (unsigned char)trimmed->data[index * 2];
        unsigned char low_byte = (unsigned char)trimmed->data[index * 2 + 1];
        int high = m_rt_crypto_hex_digit(high_byte);
        if (high < 0) {
            char message[64];
            snprintf(message, sizeof message, "invalid hex character `%c`", (char)high_byte);
            if (error) *error = m_text(message);
            free(bytes);
            return false;
        }
        int low = m_rt_crypto_hex_digit(low_byte);
        if (low < 0) {
            char message[64];
            snprintf(message, sizeof message, "invalid hex character `%c`", (char)low_byte);
            if (error) *error = m_text(message);
            free(bytes);
            return false;
        }
        bytes[index] = (uint8_t)((high << 4) | low);
    }
    *out = m_rt_crypto_list_from_bytes(bytes, count);
    free(bytes);
    return true;
}

static bool m_rt_constant_time_equals(MStr *left, MStr *right) {
    if (left->len != right->len) return false;
    uint8_t difference = 0;
    for (size_t index = 0; index < left->len; index++) {
        difference |= (uint8_t)((unsigned char)left->data[index] ^ (unsigned char)right->data[index]);
    }
    return difference == 0;
}

static bool m_rt_constant_time_equals_bytes(MIntList left, MIntList right) {
    if (left.len != right.len) return false;
    uint8_t difference = 0;
    for (size_t index = 0; index < left.len; index++) {
        difference |= (uint8_t)((left.items[index] & 0xff) ^ (right.items[index] & 0xff));
    }
    return difference == 0;
}

/* Fill `out` with `count` cryptographically secure random bytes. Returns true
 * on success. count must be in 0..=16 MiB; failures fill *error with a message
 * and leave *out empty. */
static bool m_rt_crypto_random_bytes(int64_t count, MIntList *out, MStr **error) {
    if (count < 0 || count > 16 * 1024 * 1024) {
        if (error) *error = m_text("randomBytes count is out of range");
        return false;
    }
    size_t length = (size_t)count;
    uint8_t *bytes = NULL;
    if (length) {
        bytes = (uint8_t *)malloc(length);
        if (!bytes) {
            fputs("morrow: out of memory\n", stderr);
            exit(1);
        }
    }
    FILE *source = fopen("/dev/urandom", "rb");
    if (!source) {
        if (error) *error = m_text("cannot open the system random source");
        free(bytes);
        return false;
    }
    size_t read = length ? fread(bytes, 1, length, source) : 0;
    fclose(source);
    if (read != length) {
        if (error) *error = m_text("cannot read the system random source");
        free(bytes);
        return false;
    }
    *out = m_rt_crypto_list_from_bytes(bytes, length);
    free(bytes);
    return true;
}
