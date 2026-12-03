// SPDX-License-Identifier: Apache-2.0
// Helpers shared by every kernel. Activations and weights are read as 32-bit words; no 8-bit or
// 16-bit storage extension is needed.

uint f32_to_f16(float v) {
    uint x = floatBitsToUint(v);
    uint sign = (x >> 16) & 0x8000u;
    uint e = (x >> 23) & 0xffu;
    uint m = x & 0x7fffffu;
    if (e == 0xffu) {
        return sign | 0x7c00u | (m != 0u ? 0x200u : 0u);
    }
    int ne = int(e) - 112;
    if (ne >= 31) {
        return sign | 0x7c00u;
    }
    if (ne <= 0) {
        if (ne < -10) {
            return sign;
        }
        m |= 0x800000u;
        uint shift = uint(14 - ne);
        uint h = m >> shift;
        uint rem = m & ((1u << shift) - 1u);
        uint half_way = 1u << (shift - 1u);
        if (rem > half_way || (rem == half_way && (h & 1u) != 0u)) {
            h++;
        }
        return sign | h;
    }
    uint h = sign | (uint(ne) << 10) | (m >> 13);
    uint rem = m & 0x1fffu;
    if (rem > 0x1000u || (rem == 0x1000u && (h & 1u) != 0u)) {
        h++;
    }
    return h;
}

float f16_to_f32(uint h) {
    return unpackHalf2x16(h & 0xffffu).x;
}

int dot4s(uint a, uint b) {
    int s = 0;
    for (int k = 0; k < 4; k++) {
        s += bitfieldExtract(int(a), 8 * k, 8) * bitfieldExtract(int(b), 8 * k, 8);
    }
    return s;
}

// `a` holds four unsigned bytes, `b` four signed ones.
int dot4us(uint a, uint b) {
    int s = 0;
    for (int k = 0; k < 4; k++) {
        s += int(bitfieldExtract(a, 8 * k, 8)) * bitfieldExtract(int(b), 8 * k, 8);
    }
    return s;
}
