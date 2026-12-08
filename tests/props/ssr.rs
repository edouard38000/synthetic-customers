//! Generators for the SSR properties: five similarities as a Scorer gives them (γ in [0, 1]),
//! with ties, all-equal sets, and the values no Scorer should give but SSR must survive (NaN,
//! infinities, subnormals, huge numbers); and ε as `SsrScorer::new` accepts it (finite, ≥ 0).

use std::ops::ControlFlow;

use ephyra::Source;
use synthetic_customers::ssr::{Distribution, similarities_to_distribution};

/// One similarity.
fn similarity(g: &mut Source) -> f64 {
    match g.int(0..=5u8) {
        // γ = (1 + cos) / 2 of real vectors.
        0 | 1 => g.f64(),
        // A handful of values, so ties (and ties at the minimum) are common.
        2 => *g.pick(&[0.0, -0.0, 0.25, 0.5, 0.5 + f64::EPSILON, 1.0]),
        3 => *g.pick(&[
            f64::NAN,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::MIN_POSITIVE,
            5e-324,
            f64::MAX,
            f64::MIN,
            1e300,
            -1e300,
        ]),
        // Any bit pattern.
        _ => g.f64_bits(),
    }
}

/// Five similarities: all equal, or each drawn on its own.
pub fn similarities(g: &mut Source) -> Distribution {
    if g.bool_with(0.15) {
        [similarity(g); 5]
    } else {
        std::array::from_fn(|_| similarity(g))
    }
}

/// ε: the default 0, a small one, anything in [0, 1), or a huge finite one.
pub fn epsilon(g: &mut Source) -> f64 {
    match g.int(0..=3u8) {
        0 => 0.0,
        1 => *g.pick(&[1e-12, 0.01, 0.1, 1.0, 5e-324]),
        2 => g.f64(),
        _ => *g.pick(&[1e10, 1e300, f64::MAX]),
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct OneSet {
    pub similarities: Distribution,
    pub epsilon: f64,
}

pub fn one_set(g: &mut Source) -> OneSet {
    OneSet {
        similarities: similarities(g),
        epsilon: epsilon(g),
    }
}

/// Several Anchor sets' distributions to average: each one eq. 8 of some similarities, or (as
/// no Scorer gives it) a raw array holding NaN or infinity.
#[derive(Debug, Clone, PartialEq)]
pub struct ManySets {
    pub distributions: Vec<Distribution>,
}

pub fn many_sets(g: &mut Source) -> ManySets {
    let n = if g.bool_with(0.1) {
        0
    } else {
        g.int(1..=8usize)
    };
    let distributions = (0..n)
        .map(|_| {
            if g.bool_with(0.1) {
                std::array::from_fn(|_| *g.pick(&[0.0, 0.5, 1.0, f64::NAN, f64::INFINITY]))
            } else {
                similarities_to_distribution(&similarities(g), epsilon(g))
            }
        })
        .collect();
    ManySets { distributions }
}

pub fn shrink_many_sets(
    m: &ManySets,
    visit: &mut dyn FnMut(ManySets) -> ControlFlow<()>,
) -> ControlFlow<()> {
    for i in 0..m.distributions.len() {
        let mut distributions = m.distributions.clone();
        distributions.remove(i);
        visit(ManySets { distributions })?;
    }
    ControlFlow::Continue(())
}
