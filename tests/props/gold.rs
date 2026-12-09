//! Generators and the oracle for the Spearman properties: two equal-length columns, either any
//! `f64` (NaN and infinities included) or drawn from a few values so ties are everywhere; and
//! ranks and Pearson's r computed the slow, obvious way in exact integers.

use std::ops::ControlFlow;

use ephyra::Source;

/// Two columns of the same length (as `gold::measure` passes them: predicted and human).
#[derive(Debug, Clone, PartialEq)]
pub struct Columns {
    pub a: Vec<f64>,
    pub b: Vec<f64>,
}

fn any_value(g: &mut Source) -> f64 {
    match g.int(0..=3u8) {
        0 => 1.0 + 4.0 * g.f64(),
        1 => f64::from(g.int(1..=5u8)),
        2 => *g.pick(&[f64::NAN, f64::INFINITY, f64::NEG_INFINITY, 0.0, -0.0, 1e308]),
        _ => g.f64_bits(),
    }
}

/// A value from a few, -0.0 and 0.0 among them, so most columns hold ties.
fn tied_value(g: &mut Source, few: usize) -> f64 {
    const VALUES: [f64; 8] = [-0.0, 0.0, 1.0, 2.0, 2.5, 3.0, 5.0, -7.25];
    VALUES[g.int(0..few.min(VALUES.len()))]
}

fn len(g: &mut Source) -> usize {
    match g.int(0..=3u8) {
        0 => g.int(0..=3usize),
        1 => g.int(0..=12usize),
        _ => g.int(0..=200usize),
    }
}

/// Any finite or non-finite values.
pub fn any_columns(g: &mut Source) -> Columns {
    let n = len(g);
    Columns {
        a: (0..n).map(|_| any_value(g)).collect(),
        b: (0..n).map(|_| any_value(g)).collect(),
    }
}

/// Finite values with many ties.
pub fn tied_columns(g: &mut Source) -> Columns {
    let n = len(g);
    let (fa, fb) = (g.int(1..=8usize), g.int(1..=8usize));
    Columns {
        a: (0..n).map(|_| tied_value(g, fa)).collect(),
        b: (0..n).map(|_| tied_value(g, fb)).collect(),
    }
}

/// Drop one row at a time, keeping both columns the same length.
pub fn shrink_columns(
    c: &Columns,
    visit: &mut dyn FnMut(Columns) -> ControlFlow<()>,
) -> ControlFlow<()> {
    let n = c.a.len();
    if n > 0 {
        visit(Columns {
            a: Vec::new(),
            b: Vec::new(),
        })?;
    }
    for i in 0..n {
        let (mut a, mut b) = (c.a.clone(), c.b.clone());
        a.remove(i);
        b.remove(i);
        visit(Columns { a, b })?;
    }
    ControlFlow::Continue(())
}

/// Twice each value's rank, by counting (finite values only): 2 × (1 + values below) + (equal
/// values − 1). Twice, so a tie's average rank stays an integer.
pub fn doubled_ranks(values: &[f64]) -> Vec<i128> {
    values
        .iter()
        .map(|&v| {
            let below = values.iter().filter(|&&w| w < v).count() as i128;
            let equal = values.iter().filter(|&&w| w == v).count() as i128;
            2 * (1 + below) + (equal - 1)
        })
        .collect()
}

/// Pearson's r of two integer columns: covariance and variances exact in integers (scaled by
/// n² so no division happens), one rounding at the end. 0 when a column is constant.
pub fn pearson_exact(a: &[i128], b: &[i128]) -> f64 {
    let n = a.len() as i128;
    let (sa, sb): (i128, i128) = (a.iter().sum(), b.iter().sum());
    let cov: i128 = a
        .iter()
        .zip(b)
        .map(|(x, y)| (n * x - sa) * (n * y - sb))
        .sum();
    let va: i128 = a.iter().map(|x| (n * x - sa).pow(2)).sum();
    let vb: i128 = b.iter().map(|y| (n * y - sb).pow(2)).sum();
    if va == 0 || vb == 0 {
        return 0.0;
    }
    cov as f64 / ((va as f64) * (vb as f64)).sqrt()
}
