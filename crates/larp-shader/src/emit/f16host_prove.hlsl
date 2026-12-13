// `LARP_F16_HOST_ROUND`'s proof on a card (`f16host_tests`): the host's own conversion of an
// f32 to a half (`(half)` here, `fptrunc float to half` in DXIL, the same instruction the
// translation emits) against the emulation's round to nearest even (`Lower::f16_bits`), ported
// to 32-bit integer operations, whose results D3D fixes. Compile with
// `dxc -T cs_6_6 -E main -enable-16bit-types`.
//
// mode 0: every f32 from `base`, 64 per thread. The translation's sequence: the host's
//         conversion, with a NaN given the emulation's NaN (the sign, the payload's top 10 bits,
//         quieted) by a select, as the host gives its own NaN. A mismatch of that adds 1 to
//         out[0] and records the input and its bits at out[4 + 2i], out[5 + 2i] (the first
//         1,000); out[1] counts the inputs that are not NaN where the bare conversion differs,
//         out[2] the thread groups that ran, out[3] the inputs where the bare conversion
//         differs (NaNs: shows the comparison saw them).
// mode 1: the ported emulation alone for inputs `base + i` (i < 2^16) at out[i], to check the
//         port against the Rust model (`f16native::model::emulated`).

RWByteAddressBuffer outb : register(u0);
cbuffer Case : register(b0) {
    uint base;
    uint mode;
};

uint emulated(uint x) {
    uint t = x >> 16;
    uint sign = t & 0x8000;
    uint a = x & 0x7FFFFFFF;
    uint rebased = a - 0x38000000;
    uint lsb = (rebased >> 13) & 1;
    uint up = rebased + 0xFFF + lsb;
    uint normal = up >> 13;
    normal = normal >= 0x7C00 ? 0x7C00 : normal;
    normal = a == 0x7F800000 ? 0x7C00 : normal;
    uint e = a >> 23;
    uint s = 126 - e;
    s = s > 31 ? 31 : s;
    uint mant = (a & 0x7FFFFF) | 0x800000;
    mant = e == 0 ? 0 : mant;
    uint q = mant >> s;
    uint s1 = s - 1;
    uint halfbit = (mant >> (s1 & 31)) & 1;
    uint below = (1u << (s1 & 31)) - 1;
    uint rest = (mant & below) != 0 ? 1 : 0;
    uint tie = rest | (q & 1);
    uint den = q + (halfbit & tie);
    uint r = a < 0x38800000 ? den : normal;
    uint nan = ((a >> 13) & 0x3FF) | 0x7E00;
    r = a > 0x7F800000 ? nan : r;
    return r | sign;
}

[numthreads(1024, 1, 1)]
void main(uint3 group : SV_GroupID, uint index : SV_GroupIndex) {
    uint thread = group.x * 1024 + index;
    if (mode == 1) {
        if (thread < 65536) {
            outb.Store(thread * 4, emulated(base + thread));
        }
        return;
    }
    for (uint k = 0; k < 64; k++) {
        uint x = base + thread * 64 + k;
        uint host = (uint)asuint16((half)asfloat(x));
        uint t = x >> 13;
        uint nan = ((t >> 3) & 0x8000) | (t & 0x3FF) | 0x7E00;
        bool is_nan = (x & 0x7FFFFFFF) > 0x7F800000;
        uint r = is_nan ? nan : host;
        uint want = emulated(x);
        if (host != want) {
            outb.InterlockedAdd(12, 1);
            if (!is_nan) {
                outb.InterlockedAdd(4, 1);
            }
        }
        if (r != want) {
            uint i;
            outb.InterlockedAdd(0, 1, i);
            if (i < 1000) {
                outb.Store2(16 + 8 * i, uint2(x, r));
            }
        }
    }
    if (index == 0) {
        outb.InterlockedAdd(8, 1);
    }
}
