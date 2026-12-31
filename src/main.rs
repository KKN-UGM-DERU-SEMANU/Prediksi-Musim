//! 12-month wet/dry season forecast for Wediutah (Ngeposari, Semanu) with an LSTM.
//! Data: Open-Meteo history, plus NOAA's ENSO and Indian Ocean Dipole indexes.
//! Settings are chosen on 2010-2017 and scored on 2018 onward.
mod harga;
mod lstm;
mod web;
use std::{collections::BTreeMap, error::Error, fs, path::Path};

// Approximate location. Replace with a GPS reading taken in Wediutah.
const LAT: f64 = -7.99;
const LON: f64 = 110.66;
const START: &str = "1951-01-01";
const END: &str = "2026-11-30"; // last complete month to download
const VALID_FROM: i32 = 2010 * 12; // 2010-2017 chooses the settings
const TEST_FROM: i32 = 2018 * 12; // 2018 onward is held out to score the model
const HARI_HUJAN_MM: f64 = 5.0; // di bawah ini dianggap gerimis
const WET_MM: f64 = 150.0; // monthly simplification of BMKG's 50 mm per 10 days
const MONTHS: [&str; 12] = ["Jan","Feb","Mar","Apr","May","Jun","Jul","Aug","Sep","Oct","Nov","Dec"];

type Res<T> = Result<T, Box<dyn Error>>;
/// Month key = year * 12 + month (0-11).
#[derive(Clone, Copy)]
struct Month { rain: f64, rh: f64, temp: f64 }
type Weather = BTreeMap<i32, Month>;
type Index = BTreeMap<i32, f64>;

fn cached(path: &str, url: &str) -> Res<String> {
    if Path::new(path).exists() { return Ok(fs::read_to_string(path)?); }
    println!("Downloading {path} ...");
    let body = ureq::get(url).call()?.into_string()?;
    fs::create_dir_all("data")?;
    fs::write(path, &body)?;
    Ok(body)
}

/// Downloads Open-Meteo in 5-year pieces so a slow connection is less likely to time out.
fn weather_csv() -> Res<String> {
    const PATH: &str = "data/weather.csv";
    if Path::new(PATH).exists() { return Ok(fs::read_to_string(PATH)?); }
    let first: i32 = START[..4].parse()?;
    let end = std::env::var("END_DATE").unwrap_or_else(|_| END.to_string());
    let last: i32 = end[..4].parse()?;
    let mut all = String::new();
    for y in (first..=last).step_by(5) {
        let from = if y == first { START.to_string() } else { format!("{y}-01-01") };
        let to = if y + 4 >= last { end.clone() } else { format!("{}-12-31", y + 4) };
        println!("Downloading Open-Meteo {from} to {to} ...");
        let url = format!("https://archive-api.open-meteo.com/v1/archive?latitude={LAT}&longitude={LON}\
&start_date={from}&end_date={to}&daily=precipitation_sum,relative_humidity_2m_mean,temperature_2m_mean\
&timezone=Asia%2FJakarta&format=csv");
        all.push_str(&ureq::get(&url).timeout(std::time::Duration::from_secs(120)).call()?.into_string()?);
        all.push('\n');
    }
    fs::create_dir_all("data")?;
    fs::write(PATH, &all)?;
    Ok(all)
}

fn days_in(y: i32, m: i32) -> u32 {
    match m {
        2 if (y % 4 == 0 && y % 100 != 0) || y % 400 == 0 => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// CSV rows: date,rain,humidity,temperature. Incomplete months are dropped.
fn parse_weather(csv: &str) -> Weather {
    let mut acc: BTreeMap<i32, (f64, f64, f64, u32)> = BTreeMap::new();
    for line in csv.lines() {
        let c: Vec<&str> = line.trim().split(',').collect();
        if c.len() < 4 || c[0].len() != 10 { continue; }
        let (Some(Ok(y)), Some(Ok(m))) =
            (c[0].get(0..4).map(str::parse::<i32>), c[0].get(5..7).map(str::parse::<i32>)) else { continue };
        let (Ok(r), Ok(h), Ok(t)) = (c[1].parse::<f64>(), c[2].parse::<f64>(), c[3].parse::<f64>()) else { continue };
        let e = acc.entry(y * 12 + m - 1).or_default();
        e.0 += r; e.1 += h; e.2 += t; e.3 += 1;
    }
    acc.into_iter()
        .filter(|&(k, v)| v.3 == days_in(k.div_euclid(12), k.rem_euclid(12) + 1))
        .map(|(k, v)| (k, Month { rain: v.0, rh: v.1 / v.3 as f64, temp: v.2 / v.3 as f64 }))
        .collect()
}

/// NOAA oni.ascii.txt: SEAS YR TOTAL ANOM, keyed by the centre month.
fn parse_oni(text: &str) -> Index {
    const S: [&str; 12] = ["DJF","JFM","FMA","MAM","AMJ","MJJ","JJA","JAS","ASO","SON","OND","NDJ"];
    text.lines().filter_map(|l| {
        let c: Vec<&str> = l.split_whitespace().collect();
        if c.len() < 4 { return None; }
        let m = S.iter().position(|&s| s == c[0])? as i32;
        Some((c[1].parse::<i32>().ok()? * 12 + m, c[3].parse().ok()?))
    }).collect()
}

/// Per calendar month means, computed only from months before `until`.
struct Climate { mean: [[f64; 3]; 12], wet: [f64; 12] }

fn climate(w: &Weather, until: i32) -> Res<Climate> {
    let mut c = Climate { mean: [[0.0; 3]; 12], wet: [0.0; 12] };
    let mut n = [0.0; 12];
    for (&k, v) in w.range(..until) {
        let m = k.rem_euclid(12) as usize;
        c.mean[m][0] += v.rain; c.mean[m][1] += v.rh; c.mean[m][2] += v.temp;
        c.wet[m] += f64::from(v.rain >= WET_MM);
        n[m] += 1.0;
    }
    for m in 0..12 {
        if n[m] == 0.0 { return Err("not enough weather history".into()); }
        for x in &mut c.mean[m] { *x /= n[m]; }
        c.wet[m] /= n[m];
    }
    Ok(c)
}

/// NOAA PSL Dipole Mode Index: each row is a year followed by 12 values.
fn parse_dmi(text: &str) -> Index {
    let mut out = Index::new();
    for line in text.lines() {
        let c: Vec<&str> = line.split_whitespace().collect();
        if c.len() != 13 { continue; }
        let Ok(y) = c[0].parse::<i32>() else { continue };
        for (m, v) in c[1..].iter().enumerate() {
            if let Ok(v) = v.parse::<f64>() {
                if v > -90.0 { out.insert(y * 12 + m as i32, v); }
            }
        }
    }
    out
}

/// The 12 months ending at `t`, plus known labels for targets before `until`.
fn sequence(w: &Weather, oni: &Index, dmi: &Index, c: &Climate, t: i32, until: i32) -> Option<lstm::Sample> {
    let mut x = [[0.0; lstm::IN]; lstm::SEQ];
    for (i, row) in x.iter_mut().enumerate() {
        let k = t - (lstm::SEQ - 1 - i) as i32;
        let v = w.get(&k)?;
        let m = k.rem_euclid(12) as usize;
        let (sin, cos) = (std::f64::consts::TAU * m as f64 / 12.0).sin_cos();
        *row = [(v.rain - c.mean[m][0]) / 100.0, (v.rh - c.mean[m][1]) / 5.0,
                v.temp - c.mean[m][2], *oni.get(&(k - 1))?, *dmi.get(&k)?, sin, cos];
    }
    let (mut offset, mut y) = ([0.0; lstm::OUT], [None; lstm::OUT]);
    for lead in 1..=lstm::OUT {
        let target = t + lead as i32;
        let q = c.wet[target.rem_euclid(12) as usize].clamp(0.03, 0.97);
        offset[lead - 1] = (q / (1.0 - q)).ln();
        if target < until {
            y[lead - 1] = w.get(&target).map(|v| f64::from(v.rain >= WET_MM));
        }
    }
    Some(lstm::Sample { x, offset, y })
}

fn train_lstm(w: &Weather, oni: &Index, dmi: &Index, c: &Climate, until: i32, decay: f64) -> lstm::Lstm {
    let data: Vec<_> = w.keys().filter(|&&t| t < until - 1)
        .filter_map(|&t| sequence(w, oni, dmi, c, t, until)).collect();
    lstm::Lstm::train(&data, decay)
}

/// (LSTM probability, usual probability, was wet) for targets in [from, to).
fn cases(w: &Weather, oni: &Index, dmi: &Index, c: &Climate, net: &lstm::Lstm,
         lead: usize, from: i32, to: i32) -> Vec<(f64, f64, f64)> {
    w.range(from..to).filter_map(|(&target, v)| {
        let s = sequence(w, oni, dmi, c, target - lead as i32, i32::MIN)?;
        let q = c.wet[target.rem_euclid(12) as usize];
        Some((net.predict(&s)[lead - 1], q, f64::from(v.rain >= WET_MM)))
    }).collect()
}

fn brier(cases: &[(f64, f64, f64)], trust: f64) -> f64 {
    cases.iter().map(|&(p, q, y)| (trust * p + (1.0 - trust) * q - y).powi(2)).sum::<f64>()
        / cases.len() as f64
}

/// Expected rainy days (>= HARI_HUJAN_MM) for calendar month `m`, weighted by the wet probability.
fn rain_days(csv: &str, w: &Weather, m: usize, p_wet: f64) -> f64 {
    let mut days: BTreeMap<i32, f64> = BTreeMap::new();
    for line in csv.lines() {
        let c: Vec<&str> = line.trim().split(',').collect();
        if c.len() < 2 || c[0].len() != 10 { continue; }
        let (Some(Ok(y)), Some(Ok(mo)), Ok(mm)) = (c[0].get(0..4).map(str::parse::<i32>),
            c[0].get(5..7).map(str::parse::<i32>), c[1].parse::<f64>()) else { continue };
        *days.entry(y * 12 + mo - 1).or_default() += f64::from(mm >= HARI_HUJAN_MM);
    }
    let mut sum = [[0.0; 2]; 2]; // [dry, wet] -> [days, months]
    for (k, v) in w.iter().filter(|(k, _)| k.rem_euclid(12) as usize == m) {
        let i = usize::from(v.rain >= WET_MM);
        sum[i][0] += days.get(k).copied().unwrap_or(0.0);
        sum[i][1] += 1.0;
    }
    let all = (sum[0][0] + sum[1][0]) / (sum[0][1] + sum[1][1]).max(1.0);
    let mean = |i: usize| if sum[i][1] > 0.0 { sum[i][0] / sum[i][1] } else { all };
    p_wet * mean(1) + (1.0 - p_wet) * mean(0)
}

fn main() -> Res<()> {
    let csv = weather_csv()?;
    let w = parse_weather(&csv);
    let mut oni = cached("data/oni.txt", "https://www.cpc.ncep.noaa.gov/data/indices/oni.ascii.txt")
        .map(|t| parse_oni(&t)).unwrap_or_default();
    if oni.is_empty() {
        println!("NOAA ONI not available: using Open-Meteo data only");
        oni = w.keys().map(|&k| (k - 1, 0.0)).collect();
    }
    let last = *w.keys().next_back().ok_or("no weather data; delete data/ and retry")?;

    // The dipole index is published late, so train and predict with the same delay.
    let raw = cached("data/dmi.txt", "https://psl.noaa.gov/gcos_wgsp/Timeseries/Data/dmi.had.long.data")
        .map(|t| parse_dmi(&t)).unwrap_or_default();
    let delay = raw.range(..=last).next_back().map(|(&k, _)| last - k);
    let dmi: Index = match delay {
        Some(d) if d <= 12 => {
            println!("Indian Ocean Dipole used with a {d}-month delay");
            raw.iter().map(|(&k, &v)| (k + d, v)).collect()
        }
        _ => {
            println!("Recent dipole data not available: continuing without it");
            w.keys().map(|&k| (k, 0.0)).collect()
        }
    };

    let c_valid = climate(&w, VALID_FROM)?;
    let c_test = climate(&w, TEST_FROM)?;
    let all = climate(&w, last + 1)?;
    const DECAYS: [f64; 3] = [0.003, 0.01, 0.03];
    println!("Training the LSTMs ...");
    let valid_nets = DECAYS.map(|d| train_lstm(&w, &oni, &dmi, &c_valid, VALID_FROM, d));
    let test_nets = DECAYS.map(|d| train_lstm(&w, &oni, &dmi, &c_test, TEST_FROM, d));
    let full_nets = DECAYS.map(|d| train_lstm(&w, &oni, &dmi, &all, i32::MAX, d));
    let latest = sequence(&w, &oni, &dmi, &all, last, i32::MIN)
        .ok_or("the latest 12 months of data are incomplete")?;
    let next = [0, 1, 2].map(|i| full_nets[i].predict(&latest));

    println!("\nmonth     season  P(wet)  usual rain  LSTM weight  accuracy  usual acc.  skill");
    let mut rows = Vec::new();
    for lead in 1..=lstm::OUT {
        // Choose penalty and LSTM weight on 2010-2017 only. Weight 0 = usual season.
        let (mut best, mut trust, mut low) = (0, 0.0, f64::INFINITY);
        for i in 0..DECAYS.len() {
            let v = cases(&w, &oni, &dmi, &c_valid, &valid_nets[i], lead, VALID_FROM, TEST_FROM);
            if v.is_empty() { return Err("not enough data to choose settings".into()); }
            for step in 0..=4 {
                let a = step as f64 / 4.0;
                let b = brier(&v, a);
                if b < low - 1e-9 { (best, trust, low) = (i, a, b); }
            }
        }
        let test = cases(&w, &oni, &dmi, &c_test, &test_nets[best], lead, TEST_FROM, i32::MAX);
        if test.is_empty() { return Err("not enough data to test the model".into()); }
        let base = brier(&test, 0.0);
        let skill = if base > 0.0 { 1.0 - brier(&test, trust) / base } else { 0.0 };
        let n = test.len() as f64;
        let hit = test.iter().filter(|&&(p, q, y)| (trust * p + (1.0 - trust) * q >= 0.5) == (y > 0.5)).count();
        let base_hit = test.iter().filter(|&&(_, q, y)| (q >= 0.5) == (y > 0.5)).count();

        let t = last + lead as i32;
        let m = t.rem_euclid(12) as usize;
        let p = trust * next[best][lead - 1] + (1.0 - trust) * all.wet[m];
        println!("{} {}  {:<6}  {:>5.0}%  {:>7.0} mm  {:>10.0}%  {:>7.0}%  {:>9.0}%  {skill:>5.2}",
            MONTHS[m], t.div_euclid(12), if p >= 0.5 { "WET" } else { "DRY" }, p * 100.0,
            all.mean[m][0], trust * 100.0, 100.0 * hit as f64 / n, 100.0 * base_hit as f64 / n);
        rows.push(web::Row { month: MONTHS[m], year: t.div_euclid(12), p_wet: p,
            usual_mm: all.mean[m][0], trust, skill,
            rain_days: rain_days(&csv, &w, m, p) });
    }
    println!("\nskill above 0 beats the usual season; LSTM weight 0% means the usual season is used");
    let past: Vec<bool> = (last - 11..=last)
        .map(|k| w.get(&k).is_some_and(|v| v.rain >= WET_MM))
        .collect();
    let data = harga::load();
    let musim: harga::Musim = w.iter().map(|(&k, v)| (k, f64::from(v.rain >= WET_MM))).collect();
    let ahead: harga::Musim = rows.iter().enumerate()
        .map(|(i, r)| (last + 1 + i as i32, r.p_wet)).collect();
    println!("Menghitung perkiraan harga ...");
    let prices = harga::forecast(&data, &musim, &ahead, last);
    web::serve(&rows, &past, &prices)?;
    Ok(())
}
