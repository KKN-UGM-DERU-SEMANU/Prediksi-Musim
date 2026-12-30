//! Small LSTM in plain Rust. It reads 12 months of history and outputs a
//! wet probability for each of the next 12 months. Its output is added to the
//! usual-season log-odds, so it only has to learn departures from normal.
pub const IN: usize = 7;
pub const SEQ: usize = 12;
pub const OUT: usize = 12;
const H: usize = 6;
const CAT: usize = IN + H + 1; // input, previous hidden state, bias
const NW: usize = 4 * H * CAT; // gate weights
const NP: usize = NW + OUT * (H + 1);
const EPOCHS: usize = 120;
const SEEDS: u64 = 3;

pub struct Sample {
    pub x: [[f64; IN]; SEQ],
    pub offset: [f64; OUT],
    /// None where the target month is unknown or held out.
    pub y: [Option<f64>; OUT],
}

fn sigmoid(z: f64) -> f64 { 1.0 / (1.0 + (-z).exp()) }

struct Step { v: [f64; CAT], g: [[f64; H]; 4], c: [f64; H], prev: [f64; H] }

/// Returns the probabilities and, when `grad` is given, adds this sample's gradient.
fn pass(p: &[f64], s: &Sample, grad: Option<&mut [f64]>) -> [f64; OUT] {
    let (mut h, mut c) = ([0.0; H], [0.0; H]);
    let mut steps = Vec::with_capacity(SEQ);
    for x in &s.x {
        let mut v = [1.0; CAT];
        v[..IN].copy_from_slice(x);
        v[IN..IN + H].copy_from_slice(&h);
        let mut g = [[0.0; H]; 4]; // input, forget, output gates and candidate
        for k in 0..4 {
            for i in 0..H {
                let row = &p[(k * H + i) * CAT..][..CAT];
                let z: f64 = row.iter().zip(&v).map(|(a, b)| a * b).sum();
                g[k][i] = if k == 3 { z.tanh() } else { sigmoid(z) };
            }
        }
        let prev = c;
        for i in 0..H {
            c[i] = g[1][i] * prev[i] + g[0][i] * g[3][i];
            h[i] = g[2][i] * c[i].tanh();
        }
        steps.push(Step { v, g, c, prev });
    }
    let mut out = [0.0; OUT];
    for (o, q) in out.iter_mut().enumerate() {
        let row = &p[NW + o * (H + 1)..][..H + 1];
        let z: f64 = row[..H].iter().zip(&h).map(|(a, b)| a * b).sum::<f64>() + row[H];
        *q = sigmoid(z + s.offset[o]);
    }
    let Some(grad) = grad else { return out };

    // Backpropagation through time.
    let mut dh = [0.0; H];
    for o in 0..OUT {
        let Some(y) = s.y[o] else { continue };
        let err = out[o] - y;
        let at = NW + o * (H + 1);
        for i in 0..H {
            grad[at + i] += err * h[i];
            dh[i] += err * p[at + i];
        }
        grad[at + H] += err;
    }
    let mut dc = [0.0; H];
    for st in steps.iter().rev() {
        let mut dprev_h = [0.0; H];
        let mut dprev_c = [0.0; H];
        for i in 0..H {
            let t = st.c[i].tanh();
            let dci = dc[i] + dh[i] * st.g[2][i] * (1.0 - t * t);
            let [a, f, o, n] = [st.g[0][i], st.g[1][i], st.g[2][i], st.g[3][i]];
            let dz = [
                dci * n * a * (1.0 - a),
                dci * st.prev[i] * f * (1.0 - f),
                dh[i] * t * o * (1.0 - o),
                dci * a * (1.0 - n * n),
            ];
            dprev_c[i] = dci * f;
            for k in 0..4 {
                let at = (k * H + i) * CAT;
                for j in 0..CAT { grad[at + j] += dz[k] * st.v[j]; }
                for j in 0..H { dprev_h[j] += dz[k] * p[at + IN + j]; }
            }
        }
        dh = dprev_h;
        dc = dprev_c;
    }
    out
}

fn init(seed: u64) -> Vec<f64> {
    let mut state = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
    let mut p: Vec<f64> = (0..NP).map(|_| {
        state ^= state << 13; state ^= state >> 7; state ^= state << 17;
        ((state >> 11) as f64 / (1u64 << 53) as f64 - 0.5) * 0.3
    }).collect();
    p[NW..].fill(0.0); // start exactly at the usual season
    p
}

/// Adam with weight decay to limit overfitting.
fn train_one(data: &[Sample], seed: u64, decay: f64) -> Vec<f64> {
    let mut p = init(seed);
    let (mut m, mut v) = (vec![0.0; NP], vec![0.0; NP]);
    let count: usize = data.iter().map(|s| s.y.iter().flatten().count()).sum();
    for epoch in 1..=EPOCHS {
        let mut g = vec![0.0; NP];
        for s in data { pass(&p, s, Some(&mut g)); }
        for i in 0..NP {
            let gi = g[i] / count.max(1) as f64 + decay * p[i];
            m[i] = 0.9 * m[i] + 0.1 * gi;
            v[i] = 0.999 * v[i] + 0.001 * gi * gi;
            let mh = m[i] / (1.0 - 0.9f64.powi(epoch as i32));
            let vh = v[i] / (1.0 - 0.999f64.powi(epoch as i32));
            p[i] -= 0.01 * mh / (vh.sqrt() + 1e-8);
        }
    }
    p
}

/// Average of a few networks, which is steadier than a single one.
pub struct Lstm(Vec<Vec<f64>>);

impl Lstm {
    pub fn train(data: &[Sample], decay: f64) -> Self {
        Lstm((1..=SEEDS).map(|s| train_one(data, s, decay)).collect())
    }

    pub fn predict(&self, s: &Sample) -> [f64; OUT] {
        let mut sum = [0.0; OUT];
        for p in &self.0 {
            for (a, b) in sum.iter_mut().zip(pass(p, s, None)) { *a += b / self.0.len() as f64; }
        }
        sum
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gradient_matches_numerical() {
        let mut x = [[0.0; IN]; SEQ];
        for (t, row) in x.iter_mut().enumerate() {
            for (j, v) in row.iter_mut().enumerate() { *v = ((t * 7 + j) as f64).sin(); }
        }
        let s = Sample { x, offset: [0.3; OUT], y: [Some(1.0); OUT] };
        let mut p = init(5);
        for (i, v) in p.iter_mut().enumerate().skip(NW) { *v = (i as f64).cos() * 0.2; }
        let loss = |p: &[f64]| -> f64 { pass(p, &s, None).iter().map(|q| -q.ln()).sum() };
        let mut g = vec![0.0; NP];
        pass(&p, &s, Some(&mut g));
        for i in 0..NP {
            let (mut a, mut b) = (p.clone(), p.clone());
            a[i] += 1e-5; b[i] -= 1e-5;
            let num = (loss(&a) - loss(&b)) / 2e-5;
            assert!((num - g[i]).abs() < 1e-6, "param {i}: {num} vs {}", g[i]);
        }
    }
}
