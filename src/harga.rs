//! Perkiraan bahan pangan yang cenderung naik tiap bulan, dari data WFP (HDX).
//! Semua pilihan dihitung dari data; tidak ada daftar barang yang ditulis tetap.
use std::{collections::BTreeMap, fs, path::Path};

const URL: &str = "https://data.humdata.org/dataset/72cc0659-142b-41af-821a-cb981a852617/resource/2c0e732c-1d93-4366-8f19-0397064ac5d7/download/wfp_food_prices_idn.csv";
const PATH: &str = "data/harga.csv";
const YEARS: i32 = 8;

/// (staple?, emoji, image file name, name, unit, series names in order of preference for the price)
const BARANG: [(bool, &str, &str, &str, &str, &[&str]); 13] = [
    (false, "🌾", "gabah", "Padi (Gabah Kering Panen)", "kg", &["gkp tk. petani", "gkp", "gabah"]),
    (false, "🌽", "jagung", "Jagung pipilan", "kg", &["jagung", "maize", "corn"]),
    (false, "🍠", "singkong", "Singkong", "kg", &["singkong", "ubi kayu", "cassava"]),
    (false, "🥜", "kacang-tanah", "Kacang tanah", "kg", &["kacang tanah", "peanut", "groundnut"]),
    (true, "🍚", "beras-medium", "Beras Medium", "kg", &["beras medium", "rice (medium"]),
    (true, "🍚", "beras-premium", "Beras Premium", "kg", &["beras premium", "rice (premium", "rice (high"]),
    (true, "🥖", "tepung-terigu", "Tepung terigu", "kg", &["tepung terigu", "wheat flour", "flour (wheat"]),
    (true, "🥚", "telur", "Telur ayam ras", "kg", &["telur", "egg"]),
    (true, "🧅", "bawang-merah", "Bawang merah", "kg", &["bawang merah", "shallot", "onion"]),
    (true, "🌶️", "cabai-rawit", "Cabai rawit merah", "kg", &["cabai rawit", "chili (bird"]),
    (true, "🌶️", "cabai-keriting", "Cabai merah keriting", "kg", &["cabai merah keriting", "chili (red"]),
    (true, "🍬", "gula", "Gula", "kg", &["gula", "sugar"]),
    (true, "🫗", "minyak-goreng", "Minyak goreng", "liter", &["minyak goreng", "oil"]),
];

pub struct Bulan {
    pub bulan: i32,
    /// (direction, confidence, change in %)
    pub prediksi: Option<(&'static str, &'static str, f64)>,
    /// Estimated price after that month's change.
    pub harga: Option<f64>,
}

pub struct Harga {
    pub pokok: bool,
    pub ikon: &'static str,
    pub file: &'static str,
    pub nama: &'static str,
    pub satuan: &'static str,
    pub terakhir: Option<(i32, f64)>,
    pub bulan: Vec<Bulan>,
}

/// Price changes and price levels, each by series name.
#[derive(Default)]
pub struct Data { changes: Changes, levels: Prices }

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
fn parse(text: &str) -> Data {
    let mut lines = text.lines();
    let header = split(lines.next().unwrap_or("").trim_start_matches('\u{feff}'));
    let col = |name: &str| header.iter().position(|h| h == name);
    let (Some(date), Some(prov), Some(market), Some(item), Some(unit), Some(kind), Some(price)) =
        (col("date"), col("admin1"), col("market"), col("commodity"), col("unit"), col("pricetype"), col("price"))
    else { return Data::default() };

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
    let mut levels: BTreeMap<String, BTreeMap<i32, Vec<f64>>> = BTreeMap::new();
    for ((name, _), series) in prices {
        for (&k, &p) in &series {
            levels.entry(name.to_lowercase()).or_default().entry(k).or_default().push(p);
            if let Some(before) = series.get(&(k - 1)) {
                all.entry(name.clone()).or_default().entry(k).or_default().push((p / before - 1.0) * 100.0);
            }
        }
    }
    let middle = |all: BTreeMap<String, BTreeMap<i32, Vec<f64>>>| -> Prices {
        all.into_iter()
            .map(|(n, months)| (n, months.into_iter().map(|(k, mut v)| (k, median(&mut v))).collect()))
            .collect()
    };
    Data { changes: middle(all), levels: middle(levels) }
}

pub fn load() -> Data {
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
fn lokal() -> Data {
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
    let changes = prices.iter().map(|(name, s)| {
        let changes = s.iter().filter(|(_, &p)| p > 0.0)
            .filter_map(|(&k, &p)| s.get(&(k - 1)).filter(|&&b| b > 0.0).map(|b| (k, (p / b - 1.0) * 100.0)))
            .collect();
        (name.clone(), changes)
    }).collect();
    Data { changes, levels: prices }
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

/// Newest price of the first preferred series that has one.
fn harga_terakhir(levels: &Prices, words: &[&str]) -> Option<(i32, f64)> {
    words.iter().find_map(|w| {
        levels.iter()
            .filter(|(name, _)| name.starts_with(w))
            .filter_map(|(_, s)| s.iter().next_back().map(|(&k, &p)| (k, p)))
            .max_by_key(|x| x.0)
    })
}

/// Predictions for the 12 months after `last`, one entry per item.
pub fn forecast(data: &Data, musim: &Musim, ahead: &Musim, last: i32) -> Vec<Harga> {
    let local = lokal();
    let wet = |k: i32| ahead.get(&k).or_else(|| musim.get(&k)).copied().unwrap_or(0.5);
    BARANG.iter().map(|&(pokok, ikon, file, nama, satuan, words)| {
        // Your files are added to WFP; in months that both cover, your files win.
        let mut months = gabung(&data.changes, words);
        months.extend(gabung(&local.changes, words));
        let terakhir = harga_terakhir(&local.levels, words).or_else(|| harga_terakhir(&data.levels, words));
        let end = months.keys().next_back().copied().unwrap_or(last);
        let season = uji(&months, musim, end - 47, true).0 < uji(&months, musim, end - 47, false).0;
        let accuracy = uji(&months, musim, end - 23, season).1;
        let model = if season { latih(&months, musim, end + 1) } else { None };

        let predict = |k: i32| peluang_naik(&months, k, model.as_ref(), wet(k), wet(k - 2)).map(|(p, persen, years)| {
            // If the model and the usual size of change disagree, call it stable.
            let arah = if persen.abs() < 0.5 || (p >= 0.5) != (persen > 0.0) { "Stabil" }
                else if persen > 0.0 { "Naik" } else { "Turun" };
            let strength = (p - 0.5).abs();
            let yakin = if years >= 6 && strength >= 0.25 && accuracy >= 0.65 { "Tinggi" }
                else if years >= 4 && strength >= 0.15 && accuracy >= 0.55 { "Sedang" }
                else { "Rendah" };
            (arah, yakin, persen)
        });

        // Chain from the newest real price, including months with no data since then.
        let mut price = terakhir.map(|x| x.1);
        let mut bulan = Vec::new();
        let first = terakhir.map_or(last + 1, |x| (x.0 + 1).min(last + 1));
        for k in first..=last + 12 {
            let prediksi = predict(k);
            price = match (price, prediksi) {
                (Some(p), Some((arah, _, persen))) => Some(if arah == "Stabil" { p } else { p * (1.0 + persen / 100.0) }),
                _ => None,
            };
            if k > last {
                bulan.push(Bulan { bulan: k, prediksi, harga: price });
            }
        }
        Harga { pokok, ikon, file, nama, satuan, terakhir, bulan }
    }).collect()
}

const GAYA: &str = "<style>.kartu{display:grid;grid-template-columns:repeat(auto-fill,minmax(min(19rem,100%),1fr));gap:1rem}
.komoditas{border:2px solid var(--wet);border-radius:1.25rem;padding:1rem;background:var(--card)}
.atas{display:flex;gap:.8rem;align-items:center}.atas h3{margin:0;font-size:1.15rem}.atas div{flex:1}
.foto{width:4.5rem;height:4.5rem;border-radius:50%;object-fit:cover;display:grid;place-items:center;font-size:2.8rem;background:var(--bg)}
.pil{display:inline-block;border-radius:2rem;padding:.35rem .9rem;margin:.6rem .3rem 0 0;color:#fff;font-weight:700;font-size:1rem}
.pil.Naik{background:#15803d}.pil.Turun{background:#c62828}.pil.Stabil{background:#546e7a}
.pil.Tinggi{background:#1565c0}.pil.Sedang{background:#b45309}.pil.Rendah{background:#6b4c9a}
.angka{font-size:1.5rem;font-weight:700}.angka.Naik{color:#16a34a}.angka.Turun{color:#dc2626}
.kotak{background:var(--bg);border-radius:.8rem;padding:.8rem;margin-top:.8rem}.kotak b{display:block;font-size:1.5rem}
.komoditas summary{margin-top:.8rem;font-weight:700}.komoditas td{font-size:.85rem;border-bottom:1px solid #8884}
.komoditas .pil{font-size:.8rem;margin:0;padding:.15rem .6rem}</style>";

const NAMA_BULAN: [&str; 12] = ["Jan","Feb","Mar","Apr","Mei","Jun","Jul","Agu","Sep","Okt","Nov","Des"];

fn label(k: i32) -> String { format!("{} {}", NAMA_BULAN[k.rem_euclid(12) as usize], k.div_euclid(12)) }

/// 26924.3 -> "Rp26.900" (rounded to Rp100, as an estimate should be).
fn rupiah(x: f64) -> String {
    let digits = (((x / 100.0).round() * 100.0) as i64).to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 { out.push('.'); }
        out.push(c);
    }
    format!("Rp{out}")
}

fn persentase(arah: &str, persen: f64) -> String {
    let tanda = match arah { "Naik" => "+", "Turun" => "-", _ => "±" };
    format!("{tanda}{:.1}%", persen.abs()).replace('.', ",")
}

fn base64(bytes: &[u8]) -> String {
    const T: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for c in bytes.chunks(3) {
        let n = (u32::from(c[0]) << 16) | (u32::from(*c.get(1).unwrap_or(&0)) << 8) | u32::from(*c.get(2).unwrap_or(&0));
        for i in 0..4 {
            out.push(if i <= c.len() { T[(n >> (18 - 6 * i) & 63) as usize] as char } else { '=' });
        }
    }
    out
}

/// Photo from data/gambar/<file>.jpg|jpeg|png|webp; the emoji is used if there is none.
fn gambar(file: &str, emoji: &str, nama: &str) -> String {
    for (ext, kind) in [("jpg", "jpeg"), ("jpeg", "jpeg"), ("png", "png"), ("webp", "webp")] {
        if let Ok(bytes) = fs::read(format!("data/gambar/{file}.{ext}")) {
            return format!("<img class=\"foto\" alt=\"{nama}\" src=\"data:image/{kind};base64,{}\">", base64(&bytes));
        }
    }
    format!("<span class=\"foto\">{emoji}</span>")
}

fn kartu(h: &Harga) -> String {
    let dasar = match h.terakhir {
        Some((k, p)) => format!("Harga data terakhir ({}): {}/{}", label(k), rupiah(p), h.satuan),
        None => "Data harga belum tersedia".to_string(),
    };
    let mut atas = String::new();
    let mut isi = String::new();
    if let Some(b) = h.bulan.iter().find(|b| b.prediksi.is_some()) {
        if let Some((arah, yakin, persen)) = b.prediksi {
            atas = format!("<span class=\"angka {arah}\">{}</span>", persentase(arah, persen));
            isi = format!("<span class=\"pil {arah}\">{arah}</span><span class=\"pil {yakin}\">Tingkat kepercayaan: {yakin}</span>");
            if let Some(p) = b.harga {
                isi += &format!("<div class=\"kotak\">Perkiraan harga {}<b>{}/{}</b></div>", label(b.bulan), rupiah(p), h.satuan);
            }
            let rows: String = h.bulan.iter().map(|b| match b.prediksi {
                Some((arah, yakin, persen)) => format!("<tr><td>{}</td><td class=\"{arah}\">{}</td><td>{}</td><td><span class=\"pil {yakin}\">{yakin}</span></td></tr>",
                    label(b.bulan), persentase(arah, persen), b.harga.map_or("-".into(), rupiah)),
                None => format!("<tr><td>{}</td><td colspan=\"3\">Data belum tersedia</td></tr>", label(b.bulan)),
            }).collect();
            isi += &format!("<details><summary>Lihat 12 bulan</summary><table><tr><th>Bulan</th><th>Ubah</th><th>Harga</th><th>Kepercayaan</th></tr>{rows}</table></details>");
        }
    }
    format!("<div class=\"komoditas\"><div class=\"atas\">{}<div><h3>{}</h3><small>{dasar}</small></div>{atas}</div>{isi}</div>",
        gambar(h.file, h.ikon, h.nama), h.nama)
}

/// Current prices, fetched by the visitor's browser from Badan Pangan Nasional.
/// PROVINSI is the panel's own id for DI Yogyakarta; empty means national average.
const HARGA_KINI: &str = r##"<section><h2>Harga saat ini</h2>
<p class="note" id="kini-status">Memuat harga dari Badan Pangan Nasional...</p>
<div id="kini"></div>
<p class="note">Sumber: <a href="https://panelharga.badanpangan.go.id">Panel Harga Badan Pangan Nasional</a>.</p></section>
<script>
(() => {
  const PROVINSI = "";
  const status = document.getElementById("kini-status");
  const box = document.getElementById("kini");
  const rupiah = n => "Rp" + Math.round(n).toLocaleString("id-ID");
  // Collect every {name, today} object, wherever it sits in the reply.
  const cari = (x, out) => {
    if (x && typeof x === "object") {
      if (typeof x.name === "string" && Number(x.today) > 0) out.push(x);
      else Object.values(x).forEach(v => cari(v, out));
    }
    return out;
  };
  const muat = async (level, judul) => {
    const url = "https://api-panelhargav2.badanpangan.go.id/api/front/harga-pangan-informasi?province_id="
      + PROVINSI + "&city_id=&level_harga_id=" + level;
    const reply = await fetch(url, { signal: AbortSignal.timeout(20000) });
    if (!reply.ok) throw new Error(reply.status);
    const list = cari(await reply.json(), [])
      .filter(x => !/daging|sapi|kerbau|pedaging|broiler|livebird|\b(ikan|udang|cumi|teri|bandeng|kembung|tongkol|cakalang|lele)\b/i.test(x.name));
    if (!list.length) throw new Error("kosong");
    const h3 = document.createElement("h3");
    h3.textContent = judul + (PROVINSI ? " (DI Yogyakarta)" : " (rata-rata nasional)");
    const grid = document.createElement("div");
    grid.className = "kartu";
    for (const item of list) {
      const card = document.createElement("div");
      card.className = "komoditas";
      const name = document.createElement("div");
      name.textContent = item.name;
      const price = document.createElement("b");
      price.className = "angka";
      price.textContent = rupiah(Number(item.today));
      card.append(name, price);
      const before = Number(item.yesterday);
      if (before > 0) {
        const change = (Number(item.today) / before - 1) * 100;
        const tag = document.createElement("div");
        tag.className = change > 0.05 ? "angka Naik" : change < -0.05 ? "angka Turun" : "";
        tag.style.fontSize = "1rem";
        tag.textContent = (change > 0.05 ? "▲ " : change < -0.05 ? "▼ " : "➖ ")
          + Math.abs(change).toFixed(1).replace(".", ",") + "% dari kemarin";
        card.append(tag);
      }
      grid.append(card);
    }
    box.append(h3, grid);
  };
  Promise.allSettled([muat(3, "Eceran di pasar"), muat(1, "Tingkat petani")]).then(r => {
    status.textContent = r.some(x => x.status === "fulfilled")
      ? "Diambil " + new Date().toLocaleString("id-ID")
      : "Harga saat ini belum bisa dimuat. Coba lagi nanti atau buka situs Panel Harga.";
  });
})();
</script>"##;

/// Both price sections of the web page.
pub fn bagian(list: &[Harga]) -> String {
    let section = |pokok: bool, title: &str| {
        let cards: String = list.iter().filter(|h| h.pokok == pokok).map(kartu).collect();
        let latest: Vec<String> = list.iter().filter(|h| h.pokok == pokok)
            .filter_map(|h| h.terakhir.map(|(k, _)| format!("{} {}", h.nama, label(k))))
            .collect();
        format!("<section><h2>{title}</h2><div class=\"kartu\">{cards}</div>\
<div class=\"note\"> <br>
Keterangan:
<br>- Tingkat kepercayaan prediksi: Rendah (0-40%), Sedang (40-60%), atau Tinggi (60-100%).
<br>- Kenaikan dan penurunan harga dibandingkan dari bulan sebelumnya.
<br>Data terakhir: {}.</div></section>",
            if latest.is_empty() { "belum ada".to_string() } else { latest.join(", ") })
    };
    GAYA.to_string() + HARGA_KINI + &section(false, "Perkiraan harga hasil tanaman") + &section(true, "Perkiraan harga bahan pokok")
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