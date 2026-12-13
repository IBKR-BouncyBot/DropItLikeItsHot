//! `LARP_DSP_AVX2=1` (off unless set): the reverb convolution's complex multiply-accumulate
//! over its partitions with AVX2 and FMA, eight floats (four bins) at a time, on a processor
//! that has both. Ported from larpcity/larp #2264 (Kisanae, e902f10e0; GPL-3.0-or-later); here
//! written for this
//! module's interleaved spectra (`[re, im, re, im, ...]`) and loaded unaligned. The sums are
//! the same up to float rounding (a fused multiply-add rounds once), so it is a switch for an
//! A/B; without it, or without AVX2 and FMA, the scalar loop runs as before.

use std::sync::OnceLock;

/// Whether the AVX2 kernel runs: the switch is on and the processor has AVX2 and FMA.
pub(super) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let asked = std::env::var("LARP_DSP_AVX2").is_ok_and(|v| v.trim() == "1");
        let on = asked && supported();
        if asked {
            if on {
                tracing::info!("audio DSP: reverb multiply-accumulate with AVX2 and FMA (LARP_DSP_AVX2=1)");
            } else {
                tracing::info!("audio DSP: LARP_DSP_AVX2=1 asked, but this processor lacks AVX2 or FMA: scalar");
            }
        }
        on
    })
}

/// The processor has AVX2 and FMA.
pub(super) fn supported() -> bool {
    #[cfg(target_arch = "x86_64")]
    {
        std::arch::is_x86_feature_detected!("avx2") && std::arch::is_x86_feature_detected!("fma")
    }
    #[cfg(not(target_arch = "x86_64"))]
    {
        false
    }
}

/// `acc += x * h` for interleaved complex `x` and `h` (bin `b` at `2b`, `2b + 1`), as many
/// floats as the shortest of the three holds (an odd last float is left alone). Scalar.
pub(super) fn cmac_scalar(acc: &mut [f32], x: &[f32], h: &[f32]) {
    for ((a, x), h) in acc.chunks_exact_mut(2).zip(x.chunks_exact(2)).zip(h.chunks_exact(2)) {
        let (xr, xi, hr, hi) = (x[0], x[1], h[0], h[1]);
        a[0] += xr * hr - xi * hi;
        a[1] += xr * hi + xi * hr;
    }
}

/// [`cmac_scalar`] with AVX2 and FMA, which the caller has checked ([`supported`]).
#[cfg(target_arch = "x86_64")]
pub(super) fn cmac(acc: &mut [f32], x: &[f32], h: &[f32]) {
    debug_assert!(supported());
    // SAFETY: the caller checked that the processor has AVX2 and FMA.
    unsafe { cmac_avx2(acc, x, h) }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2,fma")]
unsafe fn cmac_avx2(acc: &mut [f32], x: &[f32], h: &[f32]) {
    use std::arch::x86_64::{
        _mm256_add_ps, _mm256_fmaddsub_ps, _mm256_loadu_ps, _mm256_movehdup_ps, _mm256_moveldup_ps,
        _mm256_mul_ps, _mm256_permute_ps, _mm256_storeu_ps,
    };
    let len = acc.len().min(x.len()).min(h.len()) & !1;
    let whole = len / 8 * 8;
    let mut i = 0;
    while i < whole {
        // SAFETY: `i + 8 <= whole <= len` floats of each slice; unaligned loads and stores.
        let (xv, hv, av) = unsafe {
            (
                _mm256_loadu_ps(x.as_ptr().add(i)),
                _mm256_loadu_ps(h.as_ptr().add(i)),
                _mm256_loadu_ps(acc.as_ptr().add(i)),
            )
        };
        let h_re = _mm256_moveldup_ps(hv); // hr, hr per bin
        let h_im = _mm256_movehdup_ps(hv); // hi, hi
        let x_swapped = _mm256_permute_ps::<0b1011_0001>(xv); // xi, xr
        let cross = _mm256_mul_ps(x_swapped, h_im); // xi*hi, xr*hi
        // Even lanes x*hr - cross (xr*hr - xi*hi), odd lanes x*hr + cross (xi*hr + xr*hi).
        let product = _mm256_fmaddsub_ps(xv, h_re, cross);
        // SAFETY: as the loads.
        unsafe { _mm256_storeu_ps(acc.as_mut_ptr().add(i), _mm256_add_ps(av, product)) };
        i += 8;
    }
    cmac_scalar(&mut acc[whole..len], &x[whole..len], &h[whole..len]);
}

#[cfg(not(target_arch = "x86_64"))]
pub(super) fn cmac(acc: &mut [f32], x: &[f32], h: &[f32]) {
    cmac_scalar(acc, x, h);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The AVX2 kernel gives the scalar loop's sums (to float rounding), whole vectors and a
    /// tail, over many accumulations; on a processor without AVX2 and FMA there is nothing to test.
    #[test]
    fn avx2_cmac_matches_scalar() {
        if !supported() {
            return;
        }
        let mut s = 0x9e37_79b9u32;
        let mut rand = move || {
            s ^= s << 13;
            s ^= s >> 17;
            s ^= s << 5;
            s as f32 / u32::MAX as f32 - 0.5
        };
        for len in [2048usize, 2046, 10, 6, 2] {
            let (mut a, mut b) = (vec![0f32; len], vec![0f32; len]);
            for _ in 0..64 {
                let x: Vec<f32> = (0..len).map(|_| rand()).collect();
                let h: Vec<f32> = (0..len).map(|_| rand()).collect();
                cmac_scalar(&mut a, &x, &h);
                cmac(&mut b, &x, &h);
            }
            let worst = a.iter().zip(&b).map(|(p, q)| (p - q).abs()).fold(0f32, f32::max);
            assert!(worst < 1e-4, "{len} floats: worst difference {worst}");
        }
    }

    /// The scalar loop is the complex product: (1 + 2i)(3 + 4i) = -5 + 10i, added.
    #[test]
    fn scalar_cmac_is_the_complex_product() {
        let mut acc = [1.0f32, 1.0];
        cmac_scalar(&mut acc, &[1.0, 2.0], &[3.0, 4.0]);
        assert_eq!(acc, [-4.0, 11.0]);
    }
}
