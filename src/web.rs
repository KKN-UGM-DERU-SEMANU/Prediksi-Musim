//! Serves the forecast as one page at http://127.0.0.1:8080 (standard library only).
use std::io::{Read, Write};
use std::net::TcpListener;
use crate::harga::Harga;

pub struct Row {
    pub month: &'static str,
    pub year: i32,
    pub p_wet: f64,
    pub usual_mm: f64,
    pub trust: f64,
    pub skill: f64,
    pub rain_days: f64,
}

const STYLE: &str = "
:root{color-scheme:light dark;--bg:#eef6f8;--card:#fff;--ink:#10262f;--mute:#566e78;--wet:#0a7ea4;--dry:#d98a0b}
@media(prefers-color-scheme:dark){:root{--bg:#08161d;--card:#10242e;--ink:#eaf4f7;--mute:#92abb5;--wet:#35b6da;--dry:#f2ac36}}
*{box-sizing:border-box}body{margin:0;background:var(--bg);color:var(--ink);font:16px/1.5 'Trebuchet MS',system-ui,sans-serif}
header{position:relative;overflow:hidden;color:#fff;padding:4rem 1.25rem 7rem;text-align:center}
header.WET{background:linear-gradient(160deg,#06283d,#0a7ea4)}header.DRY{background:linear-gradient(160deg,#a3400a,#f0a21a)}
h1{position:relative;font-size:clamp(2rem,7vw,4rem);line-height:1.1;margin:.5rem auto;max-width:16ch}
header p{position:relative;margin:0;font-size:1.1rem}
.rain{position:absolute;inset:-60px 0 0;background:repeating-linear-gradient(105deg,transparent 0 38px,#ffffff30 38px 40px);-webkit-mask:repeating-linear-gradient(#000 0 18px,transparent 18px 60px);mask:repeating-linear-gradient(#000 0 18px,transparent 18px 60px);animation:fall .7s linear infinite}
@keyframes fall{to{transform:translateY(60px)}}
.sun{position:absolute;width:12rem;height:12rem;border-radius:50%;background:#ffd85e;top:-4rem;right:-3rem;box-shadow:0 0 0 2rem #ffd85e44,0 0 0 4rem #ffd85e22}
@media(prefers-reduced-motion:reduce){.rain{animation:none}}
main{position:relative;max-width:76rem;margin:-4rem auto 0;padding:0 1rem 3rem}
section{background:var(--card);border-radius:1.25rem;padding:1.5rem;margin-bottom:1.25rem}
h2{margin:0 0 1rem;font-size:1.25rem}
.chart{position:relative;display:grid;grid-template-columns:repeat(12,1fr);gap:.35rem;height:14rem;align-items:end;margin-bottom:1.8rem}
.bar{position:relative;border-radius:.5rem .5rem 0 0;background:var(--dry);min-height:4px}.bar.WET{background:var(--wet)}
.bar span{position:absolute;top:100%;left:0;right:0;text-align:center;font-size:.72rem}
.mark{position:absolute;left:0;right:0;border-top:2px dashed var(--mute)}
.months{display:grid;grid-template-columns:repeat(auto-fill,minmax(7rem,1fr));gap:.75rem}
.m{border-radius:1rem;padding:.8rem;text-align:center;border:2px solid var(--dry)}.m.WET{border-color:var(--wet)}
.m b{display:block;font-size:1.8rem}.m div{font-size:2rem}
small,.note{color:var(--mute)}details{overflow-x:auto}summary{cursor:pointer}
.crops{list-style:none;padding:0}.crops li{border-left:6px solid var(--dry);padding:.4rem .8rem;margin-bottom:.5rem}.crops li.WET{border-color:var(--wet)}.crops b{display:block}.crops li{display:flex;gap:.8rem;align-items:center}.crops i{font-style:normal;font-size:1.6rem;min-width:6.5rem;white-space:nowrap;text-align:center}
.crops{display:grid;grid-template-columns:repeat(auto-fill,minmax(17rem,1fr));gap:.75rem}.crops li{margin:0;background:var(--bg);border-radius:.75rem;align-items:flex-start}.crops li{flex-direction:column;gap:.3rem}.crops i{text-align:left;min-width:0}
.crops .item{display:flex;gap:.6rem;margin-top:.5rem}.item i{font-size:1.8rem}.item small{font-size:.75rem}
.Naik{color:#16a34a}.Turun{color:#dc2626}.badge{font-size:.75rem;border-radius:1rem;padding:.05rem .55rem;border:1px solid var(--mute);color:var(--mute)}.badge.Sedang{border-color:var(--dry);color:var(--ink)}.badge.Tinggi{background:var(--wet);border-color:var(--wet);color:#fff}
@media(min-width:70rem){.months{grid-template-columns:repeat(6,1fr)}}
.tiles{display:grid;grid-template-columns:repeat(auto-fit,minmax(6.5rem,1fr));gap:.6rem;text-align:center}.tiles div{background:var(--bg);border-radius:1rem;padding:.7rem}.tiles i{display:block;font-style:normal;font-size:2.6rem}
table{width:100%;border-collapse:collapse;text-align:right}td,th{padding:.4rem}td:first-child,th:first-child{text-align:left}";

fn season(p: f64) -> &'static str { if p >= 0.5 { "WET" } else { "DRY" } }

/// "Rainy season likely until Apr 2027", read from the first change of season.
fn headline(rows: &[Row]) -> String {
    let Some(first) = rows.first() else { return "Belum ada prakiraan".into() };
    let now = season(first.p_wet);
    let name = if now == "WET" { "Musim hujan" } else { "Musim kemarau" };
    match rows.iter().position(|r| season(r.p_wet) != now) {
        Some(i) => format!("{name} diperkirakan sampai {} {}", bulan(rows[i - 1].month), rows[i - 1].year),
        None => format!("{name} diperkirakan selama 12 bulan ke depan"),
    }
}

/// Indonesian display name; the program keeps English keys internally.
fn bulan(month: &str) -> &str {
    match month {
        "May" => "Mei", "Aug" => "Agu", "Oct" => "Okt", "Dec" => "Des",
        other => other,
    }
}

/// (icons, advice) for every forecast month, driven by the predicted seasons.
/// `past` holds the observed wet/dry months just before the forecast, oldest first.
/// There is no cassava emoji, so a root (🍠) stands in.
fn plan(past: &[bool], forecast: &[bool]) -> Vec<(&'static str, &'static str)> {
    let mut wet: Vec<bool> = past.iter().chain(forecast).copied().collect();
    // One dry month between wet months is a dry spell, not a new season.
    let raw = wet.clone();
    for i in 1..raw.len().saturating_sub(1) {
        if !raw[i] && raw[i - 1] && raw[i + 1] { wet[i] = true; }
    }
    let mut onset: Option<usize> = None; // start of the latest real wet season
    let mut out = Vec::new();
    for i in 0..wet.len() {
        // A season starts with two wet months in a row.
        if wet[i] && (i == 0 || !wet[i - 1]) && wet.get(i + 1).copied().unwrap_or(true) {
            onset = Some(i);
        }
        if i < past.len() { continue; }
        let age = onset.map(|o| i - o); // months since the rains began
        let next_wet = wet.get(i + 1).copied();
        let step = if !raw[i] && wet[i] {
            ("⚠️", "Ada jeda kering di tengah musim hujan: jangan menanam baru, jaga tanaman yang ada.")
        } else if wet[i] {
            match age {
                Some(0) => ("🌾🌽🍠", "Awal musim hujan: tanam padi, jagung, dan singkong setelah hujan stabil."),
                Some(1 | 2) => ("🌱", "Rawat padi, jagung, dan singkong: bersihkan rumput dan beri pupuk."),
                Some(3) if next_wet != Some(false) =>
                    ("🌽🌾🥜", "Panen jagung dan padi yang matang, lalu tanam kacang tanah atau kedelai."),
                Some(3) => ("🧺🌽🌾", "Panen jagung dan padi. Hujan segera berakhir, jangan tanam baru."),
                Some(_) => ("🥜🫘", "Rawat kacang tanah atau kedelai dan singkong."),
                None => ("⏳", "Hujan belum berlanjut: tunda menanam."),
            }
        } else if next_wet == Some(true) {
            ("🚜", "Menjelang musim hujan: bersihkan lahan dan siapkan pupuk kandang.")
        } else {
            match age {
                Some(a) if (9..=11).contains(&a) =>
                    ("🧺🍠", "Panen singkong dan jemur menjadi gaplek. Simpan benih."),
                Some(a) if a <= 7 && i > 0 && wet[i - 1] =>
                    ("🧺🥜", "Awal kemarau: panen tanaman yang sudah matang. Biarkan singkong tumbuh."),
                _ => ("☀️", "Musim kemarau: hemat air, jaga singkong, dan jangan tanam baru."),
            }
        };
        out.push(step);
    }
    out
}

const CROPS: [(&str, &str); 5] = [("🌾", "Padi"), ("🌽", "Jagung"), ("🍠", "Singkong"),
    ("🥜", "Kacang tanah"), ("🫘", "Kedelai")];

fn crops(rows: &[Row], past: &[bool]) -> String {
    let wet: Vec<bool> = rows.iter().map(|r| r.p_wet >= 0.5).collect();
    let items: String = rows.iter().zip(plan(past, &wet)).map(|(r, (icons, text))| {
        let unsure = if (0.4..=0.6).contains(&r.p_wet) { " <em>(Belum pasti, lihat kondisi lapangan.)</em>" } else { "" };
        format!("<li class=\"{}\"><i>{icons}</i><div><b>{} {}</b>{text}{unsure}</div></li>",
            season(r.p_wet), bulan(r.month), r.year)
    }).collect();
    let tiles: String = CROPS.iter()
        .map(|(icon, name)| format!("<div><i>{icon}</i>{name}</div>"))
        .collect();
    format!("<section><h2>Apa yang ditanam dan dikerjakan</h2><div class=\"tiles\">{tiles}</div><ul class=\"crops\">{items}</ul>\
<div class=\"note\">Saran mengikuti prakiraan musim dan kebiasaan tumpangsari di Gunungkidul. Waktu tanam tiap lahan bisa berbeda, \
jadi pastikan ke BPP Semanu atau kelompok tani.</div></section>")
}

fn prices_section(rows: &[Row], prices: &[Vec<Harga>], pokok: bool, title: &str) -> String {
    const B: [&str; 12] = ["Jan","Feb","Mar","Apr","Mei","Jun","Jul","Agu","Sep","Okt","Nov","Des"];
    let items: String = rows.iter().zip(prices).map(|(r, list)| {
        let text: String = list.iter().filter(|h| h.pokok == pokok).map(|h| {
            let detail = match h.prediksi {
                Some((arah, yakin, persen)) => {
                    let panah = match arah { "Naik" => "▲", "Turun" => "▼", _ => "➖" };
                    let tanda = match arah { "Naik" => "+", "Turun" => "-", _ => "±" };
                    let angka = format!("{:.1}", persen.abs()).replace('.', ",");
                    format!("<b class=\"{arah}\">{panah} {arah} {tanda}{angka}%</b> <br><span class=\"badge {yakin}\">Tingkat kepercayaan: {yakin}</span>")
                }
                None => "<small>Data belum tersedia</small>".into(),
            };
            format!("<div class=\"item\"><i>{}</i><span>{}<br>{detail}</span></div>", h.ikon, h.nama)
        }).collect();
        format!("<li><div><b>{} {}</b>{text}</div></li>", bulan(r.month), r.year)
    }).collect();
    let latest: Vec<String> = prices.first().into_iter().flatten().filter(|h| h.pokok == pokok)
        .filter_map(|h| h.sampai.map(|k| format!("{} {} {}", h.nama, B[k.rem_euclid(12) as usize], k.div_euclid(12))))
        .collect();
    format!("<section><h2>{title}</h2><ul class=\"crops\">{items}</ul>\
<div class=\"note\">Tingkat kepercayaan prediksi: Rendah, Sedang, atau Tinggi. Arah harga dibandingkan bulan \
sebelumnya. Persentase adalah nilai tengah perubahan pada bulan yang sama di tahun-tahun lalu, dari data DI Yogyakarta. Ini bukan kepastian harga.<br>Data terakhir: {}.</div></section>",
        if latest.is_empty() { "belum ada".to_string() } else { latest.join(", ") })
}

// Tema tim KKN "Deru Semanu"; aturan ini menimpa gaya dasar di atas.
const TEMA: &str = "
:root{--bg:#f7f3e6;--card:#fffdf6;--ink:#213524;--mute:#61705c;--wet:#2f7d5b;--dry:#e08a3c}
@media(prefers-color-scheme:dark){:root{--bg:#101a12;--card:#1a2a1d;--ink:#f3efdf;--mute:#a9b8a2;--wet:#55ad82;--dry:#f0a35a}}
body{font-family:system-ui,sans-serif}h1,h2,.intro b{font-family:Fraunces,Georgia,serif}
header.WET{background:linear-gradient(165deg,#1d3b27,#2f7d5b 65%,#8bab5a)}header.DRY{background:linear-gradient(165deg,#7a4a1e,#d9772f 65%,#f2b45a)}
section{border:1px solid #2f7d5b30;box-shadow:0 8px 24px #21352414;border-radius:1.5rem 0.4rem}
h2::before{content:'🌿 '}.merek{font-family:'Great Vibes',cursive;font-size:2.4rem;position:relative;margin:0}
.logo{position:relative;width:6rem;height:6rem;border-radius:50%;object-fit:cover}
footer{text-align:center;color:var(--mute);padding:0 1rem 2rem}
.intro{position:fixed;inset:0;z-index:99;overflow:hidden;pointer-events:none;animation:hilang 3.2s forwards}
.tirai{position:absolute;inset:0;background:#1d3b27;animation:pudar .5s .55s forwards}
.daun{position:absolute;width:36vmax;height:36vmax;margin:-18vmax;border-radius:0 100% 0 100%;box-shadow:0 4px 18px #0006;animation:sibak 1.6s cubic-bezier(.6,0,.3,1) forwards}
.daun::after{content:'';position:absolute;left:50%;top:-18%;height:136%;width:3px;background:#fff5;transform:rotate(45deg)}
.intro b{position:absolute;top:50%;left:0;right:0;transform:translateY(-50%);text-align:center;color:#fffdf6;font-size:clamp(2.2rem,8vw,5rem);text-shadow:0 3px 16px #000a;animation:pudar .6s 1.3s forwards}
@keyframes sibak{0%,35%{transform:translate(0,0) rotate(var(--r))}100%{transform:translate(var(--x),var(--y)) rotate(calc(var(--r) + 140deg))}}
@keyframes pudar{to{opacity:0}}@keyframes hilang{0%,99%{visibility:visible}100%{visibility:hidden}}
@media(prefers-reduced-motion:reduce){.intro{display:none}}";

/// Daun menutupi layar, lalu terbang menjauh dari tengah.
fn intro() -> String {
    const WARNA: [&str; 5] = ["#2f7d5b", "#4f9361", "#8bab5a", "#e08a3c", "#f2b45a"];
    let mut daun = String::new();
    for baris in 0..5i32 {
        for kolom in 0..5i32 {
            let i = (baris * 5 + kolom) as usize;
            // Daun tengah diarahkan ke samping agar tidak diam di tempat.
            let x = if kolom == 2 && baris == 2 { 130 } else { (kolom - 2) * 65 };
            daun += &format!("<div class=\"daun\" style=\"left:{}%;top:{}%;background:{};--r:{}deg;--x:{x}vw;--y:{}vh\"></div>",
                kolom * 25, baris * 25, WARNA[(i * 3) % 5], (i * 67) % 360, (baris - 2) * 65);
        }
    }
    format!("<div class=\"intro\" aria-hidden=\"true\"><div class=\"tirai\"></div>{daun}</div>")
}

/// Logo tim dipasang kalau file data/logo.png ada.
fn logo() -> String {
    const T: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let Ok(bytes) = std::fs::read("data/logo.png") else { return String::new() };
    let mut out = String::new();
    for c in bytes.chunks(3) {
        let n = (u32::from(c[0]) << 16) | (u32::from(*c.get(1).unwrap_or(&0)) << 8) | u32::from(*c.get(2).unwrap_or(&0));
        for i in 0..4 {
            out.push(if i <= c.len() { T[(n >> (18 - 6 * i) & 63) as usize] as char } else { '=' });
        }
    }
    format!("<img class=\"logo\" alt=\"Logo Deru Semanu\" src=\"data:image/png;base64,{out}\">")
}

fn page(rows: &[Row], past: &[bool], prices: &[Vec<Harga>]) -> String {
    let top = rows.iter().map(|r| r.usual_mm).fold(200.0, f64::max);
    let (mut bars, mut cards, mut table) = (String::new(), String::new(), String::new());
    for r in rows {
        let s = season(r.p_wet);
        let (icon, word) = if s == "WET" { ("🌧️", "Hujan") } else { ("☀️", "Kemarau") };
        let p = r.p_wet * 100.0;
        bars += &format!("<div class=\"bar {s}\" style=\"height:{:.0}%\" title=\"{} {}: {:.0} mm\"><span>{}</span></div>",
            r.usual_mm / top * 100.0, bulan(r.month), r.year, r.usual_mm, bulan(r.month));
        cards += &format!("<div class=\"m {s}\">{} {}<div>{icon}</div>{word}<b>{p:.0}%</b><small>peluang basah</small><br>💧 ± {:.0} hari hujan<br><small>(min. 5 mm)</small></div>",
            bulan(r.month), r.year, r.rain_days);
        table += &format!("<tr><td>{} {}</td><td>{:.0} mm</td><td>{:.0}%</td><td>{:.2}</td></tr>",
            bulan(r.month), r.year, r.usual_mm, r.trust * 100.0, r.skill);
    }
    let now = rows.first().map_or("WET", |r| season(r.p_wet));
    let sky = if now == "WET" { "rain" } else { "sun" };
    let title = headline(rows);
    let (opening, badge) = (intro(), logo());
    let line = 150.0 / top * 100.0;
    let plan = crops(rows, past);
    let cost = prices_section(rows, prices, false, "Perkiraan harga hasil tanaman")
        + &prices_section(rows, prices, true, "Perkiraan harga bahan pokok");
    format!("<!doctype html><html lang=\"id\"><head><meta charset=\"utf-8\">\
<meta name=\"viewport\" content=\"width=device-width,initial-scale=1\">\
<title>Prakiraan musim Wediutah</title><link rel=\"stylesheet\" href=\"https://fonts.googleapis.com/css2?family=Fraunces:wght@700&family=Great+Vibes&display=swap\">\
<style>{STYLE}{TEMA}</style></head><body>{opening}\
<header class=\"{now}\"><div class=\"{sky}\"></div>{badge}<p>Wediutah, Semanu, Gunungkidul</p><h1>{title}</h1>\
<p>Prakiraan musim 12 bulan ke depan</p></header><main>\
<section><h2>Curah hujan bulanan rata-rata</h2><div class=\"chart\">{bars}<div class=\"mark\" style=\"bottom:{line:.0}%\"></div></div>\
<div class=\"note\">Garis putus-putus: 150 mm, batas bulan basah. Tinggi batang adalah rata-rata jangka panjang.</div></section>\
<section><h2>Bulan demi bulan</h2><div class=\"months\">{cards}</div></section>\
{plan}{cost}\
<section><details><summary>Seberapa andal prakiraan ini?</summary><p class=\"note\">Bobot LSTM 0% berarti yang ditampilkan adalah pola musim biasa. \
Skor di atas 0 berarti lebih baik daripada pola biasa. Cek informasi BMKG sebelum menanam.</p>\
<table><tr><th>Bulan</th><th>Hujan rata-rata</th><th>Bobot LSTM</th><th>Skor</th></tr>{table}</table></details></section>\
</main><footer>🌿 KKN-PPM UGM Semanu 2026</footer></body></html>")
}

pub fn serve(rows: &[Row], past: &[bool], prices: &[Vec<Harga>]) -> std::io::Result<()> {
    let html = page(rows, past, prices);
    // A copy that any static web host can serve.
    std::fs::create_dir_all("site")?;
    std::fs::write("site/index.html", &html)?;
    println!("\nSaved site/index.html (upload this to publish)");
    // Salinan untuk diunggah ke hosting gratis.
    std::fs::create_dir_all("site")?;
    std::fs::write("site/index.html", &html)?;
    println!("Halaman disimpan di site/index.html");
    let listener = TcpListener::bind("127.0.0.1:8080")?;
    println!("\nOpen http://127.0.0.1:8080 in your browser (Ctrl+C to stop)");
    for stream in listener.incoming() {
        let Ok(mut stream) = stream else { continue };
        let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(2)));
        let _ = stream.read(&mut [0; 2048]);
        // A closed browser tab must not stop the server.
        let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\n\
Content-Length: {}\r\nConnection: close\r\n\r\n{html}", html.len());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::plan;

    #[test]
    fn advice_moves_with_the_onset() {
        let dry = [false; 3];
        let early = plan(&dry, &[true, true, true, true, true]);
        let late = plan(&dry, &[false, true, true, true, true]);
        assert_eq!(early[0].0, "🌾🌽🍠");
        assert_eq!(late[0].0, "🚜");
        assert_eq!(late[1].0, "🌾🌽🍠");
    }

    #[test]
    fn a_single_wet_month_is_not_a_season() {
        assert_eq!(plan(&[false], &[true, false])[0].0, "⏳");
    }
}