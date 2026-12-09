//! Generators for the Customer mix and sampling properties: shares as a user could confirm them
//! (valid for `CustomerMix::new`), sample sizes with their edges, and slices to shuffle.

use std::ops::ControlFlow;

use ephyra::Source;
use indexmap::IndexMap;

/// The raw shares of a Customer mix, as written in a run file, and how many Synthetic
/// customers to sample from it.
#[derive(Debug, Clone, PartialEq)]
pub struct Mix {
    pub attributes: IndexMap<String, IndexMap<String, f64>>,
    pub n: usize,
    /// The seed of the shuffles that pair the columns.
    pub seed: u64,
}

/// Positive weights of one attribute's values, in one of several shapes: all equal (every
/// remainder ties), round percentages, a few huge next to tiny ones, or anything in (0, 1].
fn weights(g: &mut Source) -> Vec<f64> {
    let k = match g.int(0..=3u8) {
        0 => 1,
        1 => g.int(2..=3usize),
        _ => g.int(1..=12usize),
    };
    match g.int(0..=3u8) {
        0 => vec![1.0; k],
        1 => (0..k).map(|_| f64::from(g.int(1..=100u32))).collect(),
        2 => (0..k)
            .map(|_| {
                if g.bool() {
                    f64::from(g.int(1..=1_000_000u32))
                } else {
                    f64::from(g.int(1..=1000u32)) * 1e-9
                }
            })
            .collect(),
        _ => (0..k).map(|_| 1.0 - g.f64()).collect(),
    }
}

/// Weights as shares that add up to 1, as `CustomerMix::new` expects them (it normalises them
/// again within its tolerance).
fn shares(g: &mut Source) -> Vec<f64> {
    let w = weights(g);
    let total: f64 = w.iter().sum();
    w.into_iter().map(|x| x / total).collect()
}

/// A sample size: the edges 0 and 1, a size just around a count of values, or any size up to
/// `max`.
fn size(g: &mut Source, max: usize) -> usize {
    match g.int(0..=3u8) {
        0 => *g.pick(&[0, 1, 2, 3, 7, 10, 100]),
        1 => g.int(0..=20usize),
        _ => g.int(0..=max),
    }
}

pub fn mix(g: &mut Source) -> Mix {
    let attributes = (0..g.int(1..=4usize))
        .map(|a| {
            let values = shares(g)
                .into_iter()
                .enumerate()
                .map(|(v, s)| (format!("v{v}"), s))
                .collect();
            (format!("a{a}"), values)
        })
        .collect();
    Mix {
        attributes,
        n: size(g, 1000),
        seed: g.int(0..=u64::MAX),
    }
}

/// Smaller samples first, then fewer attributes; values stay as drawn, so the shares of each
/// attribute still add up to 1.
pub fn shrink_mix(m: &Mix, visit: &mut dyn FnMut(Mix) -> ControlFlow<()>) -> ControlFlow<()> {
    for n in [0, m.n / 2, m.n.saturating_sub(1)] {
        if n < m.n {
            visit(Mix { n, ..m.clone() })?;
        }
    }
    if m.attributes.len() > 1 {
        for i in 0..m.attributes.len() {
            let mut attributes = m.attributes.clone();
            attributes.shift_remove_index(i);
            visit(Mix {
                attributes,
                ..m.clone()
            })?;
        }
    }
    ControlFlow::Continue(())
}

/// One attribute's shares and a sample size for `quota_counts`, which also runs on sizes far
/// past what a run asks for.
#[derive(Debug, Clone, PartialEq)]
pub struct Quota {
    pub shares: Vec<f64>,
    pub n: usize,
}

pub fn quota(g: &mut Source) -> Quota {
    let shares = shares(g);
    let n = if g.bool_with(0.2) {
        g.int(0..=10_000_000usize)
    } else {
        size(g, 5000)
    };
    Quota { shares, n }
}

pub fn shrink_quota(q: &Quota, visit: &mut dyn FnMut(Quota) -> ControlFlow<()>) -> ControlFlow<()> {
    for n in [0, q.n / 2, q.n.saturating_sub(1)] {
        if n < q.n {
            visit(Quota {
                n,
                shares: q.shares.clone(),
            })?;
        }
    }
    ControlFlow::Continue(())
}

/// Items to shuffle (with repeats, so a lost or doubled item shows) and the seed of the shuffle.
#[derive(Debug, Clone, PartialEq)]
pub struct Shuffle {
    pub items: Vec<u16>,
    pub seed: u64,
}

pub fn shuffle(g: &mut Source) -> Shuffle {
    let len = size(g, 300);
    let distinct = g.int(1..=u16::MAX);
    let items = (0..len).map(|_| g.int(0..distinct)).collect();
    let seed = if g.bool() {
        *g.pick(&[0, 1, u64::MAX, 0x9E37_79B9_7F4A_7C15])
    } else {
        g.int(0..=u64::MAX)
    };
    Shuffle { items, seed }
}

pub fn shrink_shuffle(
    s: &Shuffle,
    visit: &mut dyn FnMut(Shuffle) -> ControlFlow<()>,
) -> ControlFlow<()> {
    let len = s.items.len();
    for keep in [0, len / 2, len.saturating_sub(1)] {
        if keep < len {
            visit(Shuffle {
                items: s.items[..keep].to_vec(),
                seed: s.seed,
            })?;
        }
    }
    ControlFlow::Continue(())
}
