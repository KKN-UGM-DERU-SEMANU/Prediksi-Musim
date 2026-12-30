//! Perkiraan bahan pangan yang cenderung naik tiap bulan, dari data WFP (HDX).
//! Semua pilihan dihitung dari data; tidak ada daftar barang yang ditulis tetap.
use std::{collections::BTreeMap, fs, path::Path};

const URL: &str = "https://data.humdata.org/dataset/72cc0659-142b-41af-821a-cb981a852617/resource/2c0e732c-1d93-4366-8f19-0397064ac5d7/download/wfp_food_prices_idn.csv";
const PATH: &str = "data/harga.csv";
const YEARS: i32 = 8;

/// (staple?, icon, name, words that start the series name in price data)
const BARANG: [(bool, &str, &str, &[&str]); 12] = [
    (false, "🌾", "Padi (gabah)", &["gkp", "gkg", "gabah", "padi"]),
    (false, "🌽", "Jagung", &["maize", "corn", "jagung"]),
    (false, "🍠", "Singkong", &["cassava", "ubi kayu", "singkong"]),
    (false, "🥜", "Kacang tanah", &["peanut", "groundnut", "kacang tanah"]),
    (false, "🫘", "Kedelai", &["soybean", "soya bean", "kedelai"]),
    (true, "🍚", "Beras", &["rice", "beras"]),
    (true, "🥖", "Tepung terigu", &["wheat flour", "flour (wheat", "tepung terigu"]),
    (true, "🥚", "Telur ayam", &["egg", "telur"]),
    (true, "🧅", "Bawang merah", &["shallot", "onion", "bawang merah"]),
    (true, "🌶️", "Cabai rawit", &["chili (bird", "cabai rawit"]),
    (true, "🍬", "Gula", &["sugar", "gula"]),
    (true, "🫗", "Minyak goreng", &["oil", "minyak goreng"]),
];

pub struct Harga {
    pub pokok: bool,
    pub ikon: &'static str,
    pub nama: &'static str,
    /// Newest month of price data as a month key.
    pub sampai: Option<i32>,
    /// (direction, confidence, typical change in %), or None when there is not enough data.
    pub prediksi: Option<(&'static str, &'static str, f64)>,
}

/// Month -> wet (1) / dry (0), or a wet probability for forecast months.
pub type Musim = BTreeMap<i32, f64>;

/// Commodity -> month (year * 12 + month) -> median month-on-month change (%).
pub type Changes = BTreeMap<String, BTreeMap<i32, f64>>;

fn download() -> Result<(), Box<dyn std::error::Error>> {
    if Path::new(PATH).exists() { return Ok(()); }
    println!("Mengunduh data harga (sekitar 50 MB) ...");
    fs::create_dir_all("data")?;
    let tmp = "data/harga.part";
    std::io::copy(&mut ureq::get(URL).call()?.into_reader(), &mut fs::File::create(tmp)?)?;
    fs::rename(tmp, PATH)?;
    Ok(())
}

fn split(line: &str) -> Vec<String> {
    let (mut out, mut cell, mut quoted) = (Vec::new(), String::new(), false);
    for c in line.chars() {
        match c {
            '"' => quoted = !quoted,
            ',' if !quoted => out.push(std::mem::take(&mut cell)),
            _ => cell.push(c),
        }
    }
    out.push(cell);
    out
}

fn median(v: &mut [f64]) -> f64 {
    v.sort_by(f64::total_cmp);
    let n = v.len();
    if n % 2 == 1 { v[n / 2] } else { (v[n / 2 - 1] + v[n / 2]) / 2.0 }
}

/// Changes are measured inside each market first, so a new market cannot fake a rise.
pub fn parse(text: &str) -> Changes {
    let mut lines = text.lines();
    let header = split(lines.next().unwrap_or("").trim_start_matches('\u{feff}'));
    let col = |name: &str| header.iter().position(|h| h == name);
    let (Some(date), Some(prov), Some(market), Some(item), Some(unit), Some(kind), Some(price)) =
        (col("date"), col("admin1"), col("market"), col("commodity"), col("unit"), col("pricetype"), col("price"))
    else { return Changes::new() };

    let mut prices: BTreeMap<(String, String), BTreeMap<i32, f64>> = BTreeMap::new();
    for line in lines {
        let c = split(line);
        if c.len() < header.len() || !c[prov].to_uppercase().contains("YOGYAKARTA")
            || !c[kind].eq_ignore_ascii_case("retail") { continue; }
        let (Some(Ok(y)), Some(Ok(m)), Ok(p)) = (c[date].get(0..4).map(str::parse::<i32>),
            c[date].get(5..7).map(str::parse::<i32>), c[price].parse::<f64>()) else { continue };
        if p > 0.0 {
            let name = format!("{} ({})", c[item], c[unit]);
            prices.entry((name, c[market].clone())).or_default().insert(y * 12 + m - 1, p);
        }
    }
    let mut all: BTreeMap<String, BTreeMap<i32, Vec<f64>>> = BTreeMap::new();
    for ((name, _), series) in prices {
        for (&k, &p) in &series {
            if let Some(before) = series.get(&(k - 1)) {
                all.entry(name.clone()).or_default().entry(k).or_default().push((p / before - 1.0) * 100.0);
            }
        }
    }
    all.into_iter()
        .map(|(n, months)| (n, months.into_iter().map(|(k, mut v)| (k, median(&mut v))).collect()))
        .collect()
}

pub fn load() -> Changes {
    if let Err(e) = download() { println!("Data harga tidak bisa diunduh: {e}"); }
    fs::read_to_string(PATH).map(|t| parse(&t)).unwrap_or_default()
}

type Bobot = [f64; 4];
type Months = BTreeMap<i32, f64>;

/// Price history for one item and calendar month, using only years before `target`:
/// (median change %, years it rose, years with data).
fn riwayat(months: &Months, target: i32) -> Option<(f64, usize, usize)> {
    let mut v: Vec<f64> = (1..=YEARS).filter_map(|y| months.get(&(target - 12 * y)).copied()).collect();
    let naik = v.iter().filter(|&&x| x > 0.0).count();
    let dari = v.len();
    (dari >= 2).then(|| (median(&mut v), naik, dari))
}

/// Usual chance of a wet month, from observed months before `before`.
fn biasa(musim: &Musim, month: i32, before: i32) -> f64 {
    let v: Vec<f64> = musim.range(..before).filter(|(k, _)| k.rem_euclid(12) == month.rem_euclid(12))
        .map(|(_, &x)| x).collect();
    if v.is_empty() { 0.5 } else { v.iter().sum::<f64>() / v.len() as f64 }
}

/// Inputs: price habit, season of the target month, season two months earlier.
fn ciri(naik: usize, dari: usize, wet: f64, wet_before: f64) -> Bobot {
    [1.0, naik as f64 / dari as f64 - 0.5, wet - 0.5, wet_before - 0.5]
}

fn peluang(w: &Bobot, x: &Bobot) -> f64 {
    1.0 / (1.0 + (-w.iter().zip(x).map(|(a, b)| a * b).sum::<f64>()).exp())
}

/// Logistic regression for one item, trained on months before `before`.
fn latih(months: &Months, musim: &Musim, before: i32) -> Option<Bobot> {
    let data: Vec<(Bobot, f64)> = months.range(..before).filter_map(|(&k, &change)| {
        let (_, naik, dari) = riwayat(months, k)?;
        Some((ciri(naik, dari, *musim.get(&k)?, *musim.get(&(k - 2))?), f64::from(change > 0.0)))
    }).collect();
    if data.len() < 36 { return None; }
    let mut w = [0.0; 4];
    for _ in 0..600 {
        let mut g = [0.0; 4];
        for (x, y) in &data {
            let err = peluang(&w, x) - y;
            for i in 0..4 { g[i] += err * x[i]; }
        }
        for i in 0..4 {
            let l2 = if i == 0 { 0.0 } else { 0.05 * w[i] };
            w[i] -= 0.5 * (g[i] / data.len() as f64 + l2);
        }
    }
    Some(w)
}

type Prices = BTreeMap<String, Months>;

/// Badan Pangan Nasional export: province rows such as D.I Yogyakarta, "Rp5,048".
fn baca_bapanas(text: &str, out: &mut Prices) {
    const BULAN: [&str; 12] = ["Januari", "Februari", "Maret", "April", "Mei", "Juni", "Juli",
        "Agustus", "September", "Oktober", "November", "Desember"];
    for line in text.lines().skip(1) {
        let c = split(line.trim_end());
        if c.len() < 6 || !c[1].contains("Yogyakarta") { continue; }
        let price: String = c[5].chars().filter(char::is_ascii_digit).collect();
        let (Ok(y), Some(m), Ok(p)) = (c[3].parse::<i32>(), BULAN.iter().position(|&b| b == c[4]),
            price.parse::<f64>()) else { continue };
        let name = c[2].to_lowercase().replace("tingkat", "tk.");
        out.entry(name).or_default().insert(y * 12 + m as i32, p);
    }
}

/// BPS table of monthly gabah prices at the mill: one year per file.
fn baca_gabah(text: &str, out: &mut Prices) {
    let mut year = None;
    for line in text.lines() {
        let c = split(line.trim_end());
        if c.len() < 13 { continue; }
        // The year row has an empty first cell; price rows do not.
        if c[0].is_empty() {
            if let Ok(y) = c[1].parse::<i32>() { year = Some(y); }
        }
        let name = match c[0].as_str() {
            "Grain Dried Milled" => "gkg penggilingan (bps)",
            "Dry Grain Harvest" => "gkp penggilingan (bps)",
            _ => continue,
        };
        let Some(y) = year else { continue };
        for m in 0..12 {
            if let Ok(p) = c[m + 1].parse::<f64>() {
                out.entry(name.to_string()).or_default().insert(y * 12 + m as i32, p);
            }
        }
    }
}

/// Manual prices, rows "YYYY-MM,komoditas,harga".
fn baca_manual(text: &str, out: &mut Prices) {
    for line in text.lines() {
        let c: Vec<&str> = line.split(',').map(str::trim).collect();
        if c.len() < 3 { continue; }
        let (Some(Ok(y)), Some(Ok(m)), Ok(p)) = (c[0].get(0..4).map(str::parse::<i32>),
            c[0].get(5..7).map(str::parse::<i32>), c[2].parse::<f64>()) else { continue };
        out.entry(c[1].to_lowercase()).or_default().insert(y * 12 + m - 1, p);
    }
}

/// Reads every price file in data/, recognised by its content (any file name).
fn lokal() -> Changes {
    let mut prices = Prices::new();
    for entry in fs::read_dir("data").into_iter().flatten().flatten() {
        let path = entry.path();
        if path.extension().is_none_or(|e| e != "csv") || path == Path::new(PATH) { continue; }
        let Ok(text) = fs::read_to_string(&path) else { continue };
        let first = text.lines().next().unwrap_or("");
        if first.contains("Kode Provinsi") { baca_bapanas(&text, &mut prices); }
        else if text.contains("Harga Gabah Bulanan") { baca_gabah(&text, &mut prices); }
        else if path.ends_with("harga_lokal.csv") { baca_manual(&text, &mut prices); }
    }
    prices.into_iter().map(|(name, s)| {
        let changes = s.iter().filter(|(_, &p)| p > 0.0)
            .filter_map(|(&k, &p)| s.get(&(k - 1)).filter(|&&b| b > 0.0).map(|b| (k, (p / b - 1.0) * 100.0)))
            .collect();
        (name, changes)
    }).collect()
}

/// Joins all series of one item into a single series (median change per month).
fn gabung(data: &Changes, words: &[&str]) -> Months {
    let flour = |t: &str| t.contains("flour") || t.contains("tepung") || t.contains("tapioca");
    let mut all: BTreeMap<i32, Vec<f64>> = BTreeMap::new();
    for (name, months) in data {
        let name = name.to_lowercase();
        // "rice flour" must count as flour, not as rice.
        if words.iter().any(|w| name.starts_with(w) && (!flour(&name) || flour(w))) {
            for (&k, &v) in months { all.entry(k).or_default().push(v); }
        }
    }
    all.into_iter().map(|(k, mut v)| (k, median(&mut v))).collect()
}

/// Chance of a rise in `target`, and how many years of history support it.
fn peluang_naik(months: &Months, target: i32, model: Option<&Bobot>, wet: f64, before: f64) -> Option<(f64, f64, usize)> {
    months.range(target - 24..target).next()?; // still being reported
    let (persen, naik, dari) = riwayat(months, target)?;
    let p = match model {
        Some(w) => peluang(w, &ciri(naik, dari, wet, before)),
        None => (naik + 1) as f64 / (dari + 2) as f64,
    };
    Some((p, persen, dari))
}

/// Test on months from..from+24: (Brier score, share of correct directions).
fn uji(months: &Months, musim: &Musim, from: i32, pakai_musim: bool) -> (f64, f64) {
    let model = if pakai_musim { latih(months, musim, from) } else { None };
    let (mut error, mut hit, mut n) = (0.0, 0.0, 0.0);
    for k in from..from + 24 {
        let Some(&actual) = months.get(&k) else { continue };
        let (wet, before) = (biasa(musim, k, from), biasa(musim, k - 2, from));
        if let Some((p, _, _)) = peluang_naik(months, k, model.as_ref(), wet, before) {
            error += (p - f64::from(actual > 0.0)).powi(2);
            hit += f64::from((p >= 0.5) == (actual > 0.0));
            n += 1.0;
        }
    }
    if n < 12.0 { (f64::INFINITY, 0.0) } else { (error / n, hit / n) }
}

/// For each of the 12 months after `last`, a prediction for every recommended crop.
pub fn forecast(data: &Changes, musim: &Musim, ahead: &Musim, last: i32) -> Vec<Vec<Harga>> {
    let local = lokal();
    let wet = |k: i32| ahead.get(&k).or_else(|| musim.get(&k)).copied().unwrap_or(0.5);
    // Per crop: series, season model (only if it tested better) and past accuracy.
    let crops: Vec<_> = BARANG.iter().map(|&(pokok, ikon, nama, words)| {
        // Your files are added to WFP; in months that both cover, your files win.
        let mut months = gabung(data, words);
        months.extend(gabung(&local, words));
        let end = months.keys().next_back().copied().unwrap_or(last);
        let season = uji(&months, musim, end - 47, true).0 < uji(&months, musim, end - 47, false).0;
        let accuracy = uji(&months, musim, end - 23, season).1;
        let model = if season { latih(&months, musim, end + 1) } else { None };
        (pokok, ikon, nama, months, model, accuracy)
    }).collect();

    (last + 1..=last + 12).map(|k| crops.iter().map(|(pokok, ikon, nama, months, model, accuracy)| {
        let prediksi = peluang_naik(months, k, model.as_ref(), wet(k), wet(k - 2)).map(|(p, persen, years)| {
            // If the model and the usual size of change disagree, call it stable.
            let arah = if persen.abs() < 0.5 || (p >= 0.5) != (persen > 0.0) { "Stabil" }
                else if persen > 0.0 { "Naik" } else { "Turun" };
            // Confidence needs both a clear signal and a good test record.
            let strength = (p - 0.5).abs();
            let yakin = if years >= 6 && strength >= 0.25 && *accuracy >= 0.65 { "Tinggi" }
                else if years >= 4 && strength >= 0.15 && *accuracy >= 0.55 { "Sedang" }
                else { "Rendah" };
            (arah, yakin, persen)
        });
        Harga { pokok: *pokok, ikon, nama, sampai: months.keys().next_back().copied(), prediksi }
    }).collect()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_gabah_price_is_not_read_as_a_year() {
        let text = ",2024,,,,,,,,,,,,\nDry Grain Harvest,6526,7322.41,-,-,-,-,-,-,-,-,-,-,-\n";
        let mut out = Prices::new();
        baca_gabah(text, &mut out);
        let s = &out["gkp penggilingan (bps)"];
        assert_eq!(s.get(&(2024 * 12)), Some(&6526.0));
        assert_eq!(s.len(), 2);
    }
}