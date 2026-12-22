#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Dimension {
    pub w: usize,
    pub h: usize,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ResizeRatio {
    pub ratio: u8,
    pub min: Dimension,
}

pub(crate) fn is_pow2(value: usize) -> bool {
    value != 0 && value.is_power_of_two()
}

fn upper_pow2(value: usize) -> usize {
    value
        .max(1)
        .checked_next_power_of_two()
        .unwrap_or(1usize << (usize::BITS - 1))
}

fn nearest_pow2(value: usize) -> usize {
    if value == 0 {
        return 0;
    }
    let upper = upper_pow2(value);
    let lower = upper / 2;
    if upper - value > value - lower {
        lower
    } else {
        upper
    }
}

const NEAR_DIMENSION_THRESHOLD: f64 = 0.03;

// Dimension ratios intentionally use floating-point approximation.
#[allow(clippy::cast_precision_loss)]
fn sanitize_dimensions(mut dim: Dimension) -> Dimension {
    dim.w = dim.w.max(1);
    dim.h = dim.h.max(1);

    let is_near = |num: usize, divisor: usize| {
        (1.0 - num as f64 / divisor as f64).abs() < NEAR_DIMENSION_THRESHOLD
    };

    if is_pow2(dim.w) && is_pow2(dim.h) {
        return dim;
    }

    if is_near(dim.w, dim.h) {
        let nearest = nearest_pow2(dim.w.saturating_add(dim.h) / 2);
        dim.w = nearest;
        dim.h = nearest;
    }

    let nearest_w = nearest_pow2(dim.w);
    if is_near(dim.w, nearest_w) {
        dim.w = nearest_w;
    }

    let nearest_h = nearest_pow2(dim.h);
    if is_near(dim.h, nearest_h) {
        dim.h = nearest_h;
    }
    dim
}

// These calculations use positive image dimensions and intentionally truncate
// the floating-point result to preserve the existing resize policy.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss
)]
fn scale_fit(number: usize, target: usize, number2: usize) -> (usize, usize) {
    let ratio = target as f64 / number as f64;
    ((number2 as f64 * ratio) as usize, target)
}

// Dimensions are positive here; the floating-point resize calculation
// intentionally truncates its result before sanitizing it.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss
)]
#[must_use]
pub fn compute_resize_dimension(dim: Dimension, target: Dimension) -> Dimension {
    let mut dim = sanitize_dimensions(dim);

    // A total ordering does not describe image sizes. Avoid upscaling either axis.
    if target.w == 0 || target.h == 0 || target.w > dim.w || target.h > dim.h {
        return dim;
    }

    if is_pow2(dim.w) || is_pow2(dim.h) {
        let target_w = target.w.saturating_mul(2);
        let target_h = target.h.saturating_mul(2);
        while dim.w >= target_w && dim.h >= target_h {
            dim.w /= 2;
            dim.h /= 2;
        }
        return dim;
    }

    let cur_ratio = dim.h.saturating_mul(1000) / dim.w;
    let target_ratio = target.h.saturating_mul(1000) / target.w;
    if cur_ratio == target_ratio {
        return target;
    }

    let max_ratio = (target.w as f64 / dim.w as f64).max(target.h as f64 / dim.h as f64);
    sanitize_dimensions(Dimension {
        w: (dim.w as f64 * max_ratio) as usize,
        h: (dim.h as f64 * max_ratio) as usize,
    })
}

// Dimensions are positive here; the floating-point resize calculation
// intentionally rounds before sanitizing its result.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss
)]
#[must_use]
pub fn compute_resize_dimension_ratio(dim: Dimension, args: ResizeRatio) -> Dimension {
    if args.ratio == 0 {
        return sanitize_dimensions(dim);
    }
    let ratio = f64::from(args.ratio);
    let mut target = sanitize_dimensions(Dimension {
        w: (dim.w as f64 / ratio).round() as usize,
        h: (dim.h as f64 / ratio).round() as usize,
    });

    if target.w < args.min.w {
        let (height, width) = scale_fit(target.w, args.min.w, target.h);
        target.w = width;
        target.h = height;
    }
    if target.h < args.min.h {
        let (width, height) = scale_fit(target.h, args.min.h, target.w);
        target.w = width;
        target.h = height;
    }

    target = sanitize_dimensions(target);
    compute_resize_dimension(dim, target)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn existing_resize_policy_cases_are_preserved() {
        assert_eq!(
            sanitize_dimensions(Dimension { w: 504, h: 516 }),
            Dimension { w: 512, h: 512 }
        );
        assert_eq!(
            sanitize_dimensions(Dimension { w: 98, h: 101 }),
            Dimension { w: 128, h: 128 }
        );
        assert_eq!(
            sanitize_dimensions(Dimension { w: 144, h: 200 }),
            Dimension { w: 144, h: 200 }
        );
        assert_eq!(
            compute_resize_dimension_ratio(
                Dimension { w: 700, h: 900 },
                ResizeRatio {
                    ratio: 2,
                    min: Dimension { w: 512, h: 512 }
                }
            ),
            Dimension { w: 512, h: 658 }
        );
    }

    #[test]
    fn target_does_not_upscale_either_dimension() {
        let source = Dimension { w: 900, h: 600 };

        assert_eq!(
            compute_resize_dimension(source, Dimension { w: 800, h: 700 }),
            source
        );
        assert_eq!(
            compute_resize_dimension(source, Dimension { w: 1000, h: 500 }),
            source
        );
    }
}
