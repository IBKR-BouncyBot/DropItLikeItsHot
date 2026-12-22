//! Samplers as the host describes them, from the console's sampler
//! description (`CreateSamplerX`), which names the hardware's sampler
//! fields. (Immediate samplers in shader code come decoded with the
//! translation.)

use windows::Win32::Graphics::Direct3D12::*;

/// The fields both forms share.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Fields {
    /// Point 0, bilinear 1, anisotropic point 2, anisotropic bilinear 3.
    mag: u32,
    min: u32,
    /// None 0, point 1, linear 2.
    mip: u32,
    /// Plain 0, minimum 1, maximum 2.
    mode: u32,
    /// Host address modes.
    address: [u32; 3],
    anisotropy: u32,
    /// Host comparison function.
    compare: u32,
    min_lod: f32,
    max_lod: f32,
    bias: f32,
    border: [f32; 4],
}

impl Fields {
    fn host(&self, visuals: bool) -> D3D12_SAMPLER_DESC {
        let linear = |f: u32| u32::from(f == 1 || f == 3);
        // Legend[FAC] (FiXaFAiL), fixafail/Legend dcb4c7f, GPL-3.0-or-later.
        // ANISO_POINT at 1x is a single point tap. Classify it before
        // LARP_ANISO_16 so the override only promotes anisotropic filters.
        let point = visuals && self.mag == 2 && self.min == 2 && self.anisotropy == 1;
        let aniso = !point && (self.mag >= 2 || self.min >= 2);
        // The console compares when the instruction says so, with the
        // sampler's function; the host needs a comparison sampler for that.
        // A sampler given a real test (less ... greater-or-equal) is one;
        // never, always and none are plain samplers.
        const LESS: u32 = 2;
        const GREATER_EQUAL: u32 = 7;
        let compares = (LESS..=GREATER_EQUAL).contains(&self.compare);
        let reduction = match self.mode {
            1 => 2,
            2 => 3,
            _ => u32::from(compares),
        };
        let filter = if aniso {
            0x55
        } else {
            linear(self.min) << 4 | linear(self.mag) << 2 | u32::from(self.mip == 2)
        };
        // MIP_FILTER_NONE uses the view's base level even with MinLOD > 0.
        let min_lod = if visuals && self.mip == 0 { 0.0 } else { self.min_lod };
        D3D12_SAMPLER_DESC {
            Filter: D3D12_FILTER((reduction << 7 | filter) as i32),
            AddressU: D3D12_TEXTURE_ADDRESS_MODE(self.address[0] as i32),
            AddressV: D3D12_TEXTURE_ADDRESS_MODE(self.address[1] as i32),
            AddressW: D3D12_TEXTURE_ADDRESS_MODE(self.address[2] as i32),
            MipLODBias: self.bias,
            MaxAnisotropy: if aniso {
                crate::aniso16::console(self.anisotropy)
            } else {
                1
            },
            ComparisonFunc: D3D12_COMPARISON_FUNC(self.compare.max(1) as i32),
            BorderColor: self.border,
            MinLOD: min_lod,
            MaxLOD: if self.mip == 0 { min_lod } else { self.max_lod },
        }
    }
}

/// `LARP_SAMPLER_BIAS2=1` (off by default; issue #312), read once: the
/// console sampler's secondary LOD bias (word 12) is added to its bias. The
/// title sets it for its upscaled modes, where the host otherwise samples
/// a mip or two too coarse.
fn secondary_bias_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = larp_core::switch::on("LARP_SAMPLER_BIAS2");
        if on {
            tracing::info!("samplers: the secondary LOD bias is added (LARP_SAMPLER_BIAS2=1)");
        }
        on
    })
}

/// `bias` with the console's `secondary` bias added: the secondary in steps
/// of 1/16 as the hardware holds it, nothing for one that is no number, and
/// the sum inside the host's range (-16 to 15.99).
fn with_secondary(bias: f32, secondary: f32) -> f32 {
    if !secondary.is_finite() || !bias.is_finite() {
        return bias;
    }
    (bias + (secondary.clamp(-16.0, 15.9375) * 16.0).round() / 16.0).clamp(-16.0, 15.99)
}

/// The console's sampler description (27 words): flags, magnification,
/// minification, mip and depth filters, filter mode, three address modes,
/// minimum and maximum LOD, LOD bias, secondary bias, anisotropy, its bias
/// and threshold, comparison, border color, then tuning words.
pub(crate) fn console(words: &[u32; 27]) -> D3D12_SAMPLER_DESC {
    let f = |i: usize| f32::from_bits(words[i]);
    Fields {
        mag: words[1],
        min: words[2],
        mip: words[3],
        mode: words[5],
        address: [words[6], words[7], words[8]],
        min_lod: f(9),
        max_lod: f(10),
        bias: if secondary_bias_on() { with_secondary(f(11), f(12)) } else { f(11) },
        anisotropy: words[13],
        compare: words[16],
        border: [f(17), f(18), f(19), f(20)],
    }
    .host(larp_shader::rc8_visuals())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rc8_visuals_point_filter_matches_immediate_sampler_before_aniso_override() {
        let mut f = Fields {
            mag: 2, min: 2, mip: 1, mode: 0, address: [1; 3], anisotropy: 1,
            compare: 1, min_lod: 2.0, max_lod: 12.0, bias: 0.0, border: [0.0; 4],
        };
        assert_eq!(f.host(false).Filter, D3D12_FILTER_ANISOTROPIC);
        for mip in 0..=2 {
            f.mip = mip;
            for (mode, reduction) in [(0, 0), (1, 0x100), (2, 0x180)] {
                f.mode = mode;
                let desc = f.host(true);
                assert_eq!(desc.Filter.0 as u32, reduction | u32::from(mip == 2));
                assert_eq!(desc.MaxAnisotropy, 1);
                let w = [mode << 29, 0x00c0_0200, mip << 26 | 0x00a0_0000, 0];
                let s = larp_shader::emit::StaticSampler::from_words(w);
                let dynamic = f.host(larp_shader::rc8_visuals());
                assert_eq!(s.filter, dynamic.Filter.0 as u32);
                assert_eq!((desc.MinLOD, desc.MaxLOD), (s.min_lod, s.max_lod));
            }
        }
        f.mode = 0;
        f.mip = 1;
        f.compare = D3D12_COMPARISON_FUNC_LESS_EQUAL.0 as u32;
        assert_eq!(f.host(true).Filter, D3D12_FILTER_COMPARISON_MIN_MAG_MIP_POINT);
        f.compare = 1;
        for (mag, min, ratio) in [(3, 3, 1), (2, 3, 1), (2, 2, 2), (2, 2, 16)] {
            f.mag = mag;
            f.min = min;
            f.anisotropy = ratio;
            assert_eq!(f.host(true).Filter, D3D12_FILTER_ANISOTROPIC);
        }
    }

    #[test]
    fn the_secondary_bias_is_added_in_sixteenths_and_held_in_range() {
        assert_eq!(with_secondary(0.0, -1.5625), -1.5625);
        assert_eq!(with_secondary(-0.5, -1.0), -1.5);
        // 1/16 steps: -0.3 is -5/16.
        assert_eq!(with_secondary(0.0, -0.3), -0.3125);
        assert_eq!(with_secondary(1.25, 0.0), 1.25);
        // No number: the bias as it is.
        assert_eq!(with_secondary(0.75, f32::NAN), 0.75);
        assert_eq!(with_secondary(0.75, f32::INFINITY), 0.75);
        assert!(with_secondary(f32::NAN, -1.0).is_nan());
        // The host's range.
        assert_eq!(with_secondary(-10.0, -100.0), -16.0);
        assert_eq!(with_secondary(10.0, 100.0), 15.99);
    }
}
