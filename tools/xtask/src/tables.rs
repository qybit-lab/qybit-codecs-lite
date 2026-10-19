//! ROM transcription from hash-pinned primary PDFs, plus independent formulas.
use crate::{Result, checked, fail, sha};
use regex::Regex;
use std::{collections::BTreeMap, fmt::Display, fs, path::Path, process::Command};
const AAC_SHA: &str = "96bc11c0eeac1d2b597f5963428b0a308c872f5f1f0b24574ed5a6f530540edc";
const AUTHOR_SHA: &str = "9bca5f486a71ab159db1270901357b2a20d0c3a8c02c4ac521f8bb3f3d3910a6";
const CD_SHA: &str = "f09976ca845ea3d28dd48f58417bcd40c1cfb0a6a52fcde09ddd3e819f29d6ee";
/// Ignore formatting, optional trailing commas and provenance comments; compare every other token,
/// including all integer ROM entries, dimensions and conditional test vectors.
pub fn compare(codec: &str, generated: &Path) -> Result<()> {
    ensure(["aac", "mp3"].contains(&codec), "unknown ROM codec")?;
    let existing = crate::root().join(format!("crates/qy-codec-{codec}/src/tables.rs"));
    let normalize = |text: String| {
        text.lines()
            .map(|line| line.split("//").next().unwrap_or(""))
            .collect::<String>()
            .chars()
            .filter(|c| !c.is_whitespace())
            .collect::<String>()
            .replace(",]", "]")
            .replace(",}", "}")
    };
    let a = normalize(fs::read_to_string(existing)?);
    let b = normalize(fs::read_to_string(generated)?);
    ensure(a == b, "generated ROM tokens differ from production")?;
    println!("{codec} ROM tokens identical: SHA256 {}", sha(a.as_bytes()));
    Ok(())
}
fn ensure(condition: bool, message: &str) -> Result<()> {
    if condition {
        Ok(())
    } else {
        Err(fail(message))
    }
}
fn num<T: std::str::FromStr>(text: &str) -> Result<T> {
    text.parse()
        .map_err(|_| fail(format!("invalid numeric table field {text}")))
}
fn text(pdf: &Path, expected: &str) -> Result<String> {
    ensure(
        sha(&fs::read(pdf)?) == expected,
        "unexpected primary-source PDF hash",
    )?;
    Ok(String::from_utf8(
        checked(
            Command::new("pdftotext")
                .args(["-q", "-layout"])
                .arg(pdf)
                .arg("-"),
        )?
        .stdout,
    )?)
}
fn section<'a>(text: &'a str, number: usize, kind: &str) -> Result<&'a str> {
    let pattern = |n| match kind {
        "aac" => format!(r"Table 4\.{n}\s+[–-]"),
        "annex" => format!(r"Table 4\.A\.{n}\s+[–-]"),
        _ => format!(r"(?m)^\s*Table {n}\s*$"),
    };
    let start = Regex::new(&pattern(number))?
        .find(text)
        .ok_or_else(|| fail("missing primary table"))?
        .end();
    let rest = &text[start..];
    let end = Regex::new(&pattern(number + 1))?
        .find(rest)
        .map_or(rest.len(), |m| m.start());
    Ok(&rest[..end])
}
fn array<T: Display>(out: &mut String, name: &str, ty: &str, values: &[T]) {
    out.push_str(&format!(
        "pub static {name}: [{ty}; {}] = [\n",
        values.len()
    ));
    for chunk in values.chunks(8) {
        out.push_str("    ");
        for v in chunk {
            out.push_str(&format!("{v}, "));
        }
        out.push('\n');
    }
    out.push_str("];\n");
}
fn tree(words: &[(u32, u8)]) -> Result<Vec<[i16; 2]>> {
    let mut nodes = vec![[i16::MIN; 2]];
    for (symbol, &(code, length)) in words.iter().enumerate() {
        ensure(
            length > 0 && length <= 31 && code < 1 << length,
            "invalid Huffman codeword",
        )?;
        let mut at = 0;
        for bit in (0..length).rev() {
            let side = ((code >> bit) & 1) as usize;
            let next = nodes[at][side];
            if bit == 0 {
                ensure(next == i16::MIN, "Huffman code collision")?;
                nodes[at][side] = -(symbol as i16 + 1);
            } else {
                if next == i16::MIN {
                    nodes[at][side] = nodes.len() as i16;
                    nodes.push([i16::MIN; 2]);
                }
                ensure(nodes[at][side] > 0, "Huffman prefix collision")?;
                at = nodes[at][side] as usize;
            }
        }
    }
    ensure(
        nodes.iter().all(|n| n.iter().all(|&v| v != i16::MIN)),
        "incomplete Huffman tree",
    )?;
    Ok(nodes)
}
fn huffman(out: &mut String, book: usize, words: &[(u32, u8)]) -> Result<()> {
    let nodes: Vec<_> = tree(words)?
        .iter()
        .map(|n| format!("[{}, {}]", n[0], n[1]))
        .collect();
    array(out, &format!("HUFF_{book}"), "[i16; 2]", &nodes);
    out.push_str("#[cfg(test)]\n");
    let words: Vec<_> = words
        .iter()
        .map(|(code, n)| format!("({code}, {n})"))
        .collect();
    array(out, &format!("CODES_{book}"), "(u32, u8)", &words);
    Ok(())
}
fn q(value: f64, bits: i32) -> i64 {
    (value * 2f64.powi(bits)).round_ties_even() as i64
}
fn math_array(
    out: &mut String,
    name: &str,
    ty: &str,
    bits: i32,
    values: impl IntoIterator<Item = f64>,
) {
    array(
        out,
        name,
        ty,
        &values.into_iter().map(|v| q(v, bits)).collect::<Vec<_>>(),
    );
}
fn write(output: &Path, out: String) -> Result<()> {
    if let Some(parent) = output.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(output, out)?;
    Ok(())
}
pub fn aac(pdf: &Path, output: &Path) -> Result<()> {
    let text = text(pdf, AAC_SHA)?;
    let mut out = format!(
        "// Generated by cargo xtask gen-aac-tables from ISO/IEC14496-3:2001.\n// PDF SHA256: {AAC_SHA}\n"
    );
    let counts = [121, 81, 81, 81, 81, 81, 81, 64, 64, 169, 169, 289];
    for (book, count) in counts.into_iter().enumerate() {
        let mut found = BTreeMap::new();
        for line in section(&text, book + 1, "annex")?.lines() {
            let f: Vec<_> = line.split_whitespace().collect();
            if ![3, 6].contains(&f.len()) {
                continue;
            }
            if !f.chunks_exact(3).all(|v| {
                v[0].chars().all(|c| c.is_ascii_digit())
                    && v[1].chars().all(|c| c.is_ascii_digit())
                    && v[2]
                        .chars()
                        .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
            }) {
                continue;
            }
            for triple in f.chunks_exact(3) {
                let index = num::<usize>(triple[0])?;
                let n = num::<u8>(triple[1])?;
                let word = u32::from_str_radix(triple[2], 16)?;
                ensure(
                    found.insert(index, (word, n)).is_none(),
                    "duplicate AAC codeword index",
                )?;
            }
        }
        ensure(
            found.len() == count && found.keys().copied().eq(0..count),
            "AAC codebook extent mismatch",
        )?;
        huffman(&mut out, book, &found.into_values().collect::<Vec<_>>())?;
    }
    let parentheses = Regex::new(r"\([^)]*\)")?;
    for (number, count, end) in [
        (73, 49, 1024),
        (74, 14, 128),
        (75, 51, 1024),
        (76, 40, 1024),
        (77, 15, 128),
        (78, 43, 1024),
        (79, 15, 128),
        (80, 47, 1024),
        (81, 15, 128),
        (82, 47, 1024),
        (83, 12, 128),
        (84, 41, 1024),
        (85, 12, 128),
    ] {
        let mut found = BTreeMap::new();
        for line in section(&text, number, "aac")?.lines() {
            let stripped = parentheses.replace_all(line, "");
            let f: Vec<_> = stripped.split_whitespace().collect();
            if ![2, 3, 4].contains(&f.len())
                || !f.iter().all(|s| s.chars().all(|c| c.is_ascii_digit()))
            {
                continue;
            }
            for pair in f.chunks_exact(2) {
                ensure(
                    found
                        .insert(num::<usize>(pair[0])?, num::<u16>(pair[1])?)
                        .is_none(),
                    "duplicate band index",
                )?;
            }
        }
        ensure(
            found.len() == count && found.keys().copied().eq(0..count),
            "AAC band extent mismatch",
        )?;
        let mut bands: Vec<_> = found.into_values().collect();
        bands.push(end);
        ensure(
            bands[0] == 0
                && bands.iter().all(|v| v % 4 == 0)
                && bands.windows(2).all(|v| v[0] < v[1]),
            "invalid AAC band boundaries",
        )?;
        array(&mut out, &format!("BANDS_{number}"), "u16", &bands);
    }
    let pi = std::f64::consts::PI;
    math_array(
        &mut out,
        "COS_Q30",
        "i32",
        30,
        (0..=2048).map(|i| (pi * i as f64 / 4096.0).cos()),
    );
    for (n, alpha) in [(1024usize, 4.0), (128, 6.0)] {
        math_array(
            &mut out,
            &format!("SIN_{n}_Q30"),
            "i32",
            30,
            (0..n).map(|i| (pi * (i as f64 + 0.5) / (2 * n) as f64).sin()),
        );
        let kernel: Vec<_> = (0..=n)
            .map(|i| {
                let x = pi
                    * alpha
                    * (1.0 - (2.0 * i as f64 / n as f64 - 1.0).powi(2))
                        .max(0.0)
                        .sqrt();
                let (mut term, mut sum) = (1.0, 1.0);
                for k in 1..100 {
                    term *= (x / (2 * k) as f64).powi(2);
                    sum += term;
                    if term < sum * 1e-17 {
                        break;
                    }
                }
                sum
            })
            .collect();
        let total = kernel.iter().sum::<f64>();
        let mut sum = 0.0;
        math_array(
            &mut out,
            &format!("KBD_{n}_Q30"),
            "i32",
            30,
            kernel[..n].iter().map(|v| {
                sum += v;
                (sum / total).sqrt()
            }),
        );
    }
    math_array(
        &mut out,
        "INV_QUANT_Q32",
        "i64",
        32,
        (0..8192).map(|i| (i as f64).powf(4.0 / 3.0)),
    );
    math_array(
        &mut out,
        "POW_QUARTER_Q32",
        "i64",
        32,
        (0..4).map(|i| 2f64.powf(i as f64 / 4.0)),
    );
    for resolution in [3, 4] {
        let half = 1 << (resolution - 1);
        math_array(
            &mut out,
            &format!("TNS_{resolution}_Q30"),
            "i32",
            30,
            (-half..half).map(|k: i32| {
                (k as f64 * pi / ((1 << resolution) - if k >= 0 { 1 } else { -1 }) as f64).sin()
            }),
        );
    }
    write(output, out)
}
pub fn mp3(author: &Path, cd: &Path, output: &Path) -> Result<()> {
    let author = text(author, AUTHOR_SHA)?;
    let cd = text(cd, CD_SHA)?;
    let mut out = format!(
        "// Generated by cargo xtask gen-mp3-tables; primary-source hashes:\n// authors1997: {AUTHOR_SHA}\n// ISO CD Annex B: {CD_SHA}\n"
    );
    for (number, book, dimension) in [
        (27, 1, 2),
        (28, 2, 3),
        (29, 3, 3),
        (30, 5, 4),
        (31, 6, 4),
        (32, 7, 6),
        (33, 8, 6),
        (34, 9, 6),
        (35, 10, 8),
        (36, 11, 8),
        (37, 12, 8),
        (38, 13, 16),
        (39, 15, 16),
        (40, 16, 16),
        (41, 24, 16),
    ] {
        let mut found = BTreeMap::new();
        for line in section(&author, number, "mp3")?.lines() {
            let f: Vec<_> = line.split_whitespace().collect();
            if ![3, 4].contains(&f.len())
                || !f.iter().all(|v| v.chars().all(|c| c.is_ascii_digit()))
            {
                continue;
            }
            let code = f[f.len() - 1];
            if !code.chars().all(|c| c == '0' || c == '1') {
                continue;
            }
            let (x, y, n) = if f.len() == 4 {
                (
                    num::<usize>(f[0])?,
                    num::<usize>(f[1])?,
                    num::<usize>(f[2])?,
                )
            } else {
                let n = code.len();
                let suffix = n.to_string();
                ensure(
                    f[1].ends_with(&suffix) && f[1].len() > suffix.len(),
                    "ambiguous fused PDF field",
                )?;
                (
                    num::<usize>(f[0])?,
                    num::<usize>(&f[1][..f[1].len() - suffix.len()])?,
                    n,
                )
            };
            ensure(
                x < dimension && y < dimension && n == code.len(),
                "invalid MP3 code table entry",
            )?;
            let value = (u32::from_str_radix(code, 2)?, n as u8);
            if let Some(previous) = found.insert(x * dimension + y, value) {
                ensure(previous == value, "conflicting MP3 table duplicate")?;
            }
        }
        ensure(
            found.len() == dimension * dimension
                && found.keys().copied().eq(0..dimension * dimension),
            "MP3 codebook extent mismatch",
        )?;
        huffman(&mut out, book, &found.into_values().collect::<Vec<_>>())?;
    }
    let quad = Regex::new(r"(?m)^\s*([01])\s+([01])\s+([01])\s+([01])\s+(\d+)\s+([01]+)\s*$")?;
    for (number, book) in [(24, 32), (25, 33)] {
        let mut found = BTreeMap::new();
        for c in quad.captures_iter(section(&author, number, "mp3")?) {
            let symbol =
                usize::from_str_radix(&format!("{}{}{}{}", &c[1], &c[2], &c[3], &c[4]), 2)?;
            let n = num::<usize>(&c[5])?;
            ensure(
                n == c[6].len()
                    && found
                        .insert(symbol, (u32::from_str_radix(&c[6], 2)?, n as u8))
                        .is_none(),
                "quad code mismatch",
            )?;
        }
        ensure(
            found.len() == 16 && found.keys().copied().eq(0..16),
            "quad codebook extent mismatch",
        )?;
        huffman(&mut out, book, &found.into_values().collect::<Vec<_>>())?;
    }
    let windows = |text: &str, decimal: &str| -> Result<BTreeMap<usize, i64>> {
        let regex = Regex::new(&format!(r"D\[\s*(\d+)\]\s*=\s*(-?\d+{decimal}\d+)"))?;
        regex
            .captures_iter(text)
            .map(|c| {
                Ok((
                    num::<usize>(&c[1])?,
                    q(num::<f64>(&c[2].replace(',', "."))?, 16),
                ))
            })
            .collect()
    };
    let window = windows(&cd, r"\.")?;
    let other = windows(&author, ",")?;
    ensure(
        window.len() == 512 && window.keys().copied().eq(0..512) && window == other,
        "primary synthesis windows differ",
    )?;
    array(
        &mut out,
        "SYNTH_D_Q16",
        "i32",
        &window.into_values().collect::<Vec<_>>(),
    );
    let entries = Regex::new(r"(?m)^\s*(\d+)\s+(\d+)\s+(\d+)\s+(\d+)\s*$")?;
    for (index, rate) in [8000, 11025, 12000, 16000, 22050, 24000, 32000, 44100, 48000]
        .into_iter()
        .enumerate()
    {
        for short in [false, true] {
            let count = if short { 12 } else { 21 };
            let mut found = BTreeMap::new();
            for c in entries.captures_iter(section(
                &author,
                42 + index * 2 + usize::from(short),
                "mp3",
            )?) {
                let (band, width, start, end) = (
                    num::<usize>(&c[1])?,
                    num::<u16>(&c[2])?,
                    num::<u16>(&c[3])?,
                    num::<u16>(&c[4])?,
                );
                ensure(
                    end >= start && width == end - start + 1,
                    "band width mismatch",
                )?;
                ensure(
                    found.insert(band, (start, end)).is_none(),
                    "duplicate MP3 band",
                )?;
            }
            ensure(
                found.len() == count && found.keys().copied().eq(0..count),
                "MP3 band extent mismatch",
            )?;
            let mut bounds: Vec<_> = found.values().map(|v| v.0).collect();
            bounds.push(found[&(count - 1)].1 + 1);
            bounds.push(if short { 192 } else { 576 });
            ensure(
                bounds.windows(2).all(|v| v[0] < v[1]),
                "MP3 band order mismatch",
            )?;
            array(
                &mut out,
                &format!("{}_{rate}", if short { "SHORT" } else { "LONG" }),
                "u16",
                &bounds,
            );
        }
    }
    let pi = std::f64::consts::PI;
    math_array(
        &mut out,
        "INV_QUANT_Q32",
        "i64",
        32,
        (0..8207).map(|i| (i as f64).powf(4.0 / 3.0)),
    );
    math_array(
        &mut out,
        "POW_QUARTER_Q32",
        "i64",
        32,
        (0..4).map(|i| 2f64.powf(i as f64 / 4.0)),
    );
    for n in [6usize, 18] {
        math_array(
            &mut out,
            &format!("IMDCT_{n}_Q40"),
            "i64",
            40,
            (0..2 * n).flat_map(|i| {
                (0..n).map(move |k| {
                    (pi / n as f64 * (i as f64 + 0.5 + n as f64 / 2.0) * (k as f64 + 0.5)).cos()
                })
            }),
        );
    }
    math_array(
        &mut out,
        "SYNTH_N_Q40",
        "i64",
        40,
        (0..64).flat_map(|i| {
            (0..32).map(move |k| ((16 + i) as f64 * (2 * k + 1) as f64 * pi / 64.0).cos())
        }),
    );
    let long: Vec<_> = (0..36)
        .map(|i| (pi / 36.0 * (i as f64 + 0.5)).sin())
        .collect();
    let short: Vec<_> = (0..12)
        .map(|i| (pi / 12.0 * (i as f64 + 0.5)).sin())
        .collect();
    for (name, values) in [
        ("WINDOW_LONG", long.clone()),
        ("WINDOW_SHORT", short.clone()),
        (
            "WINDOW_START",
            [
                long[..18].to_vec(),
                vec![1.0; 6],
                short[6..].to_vec(),
                vec![0.0; 6],
            ]
            .concat(),
        ),
        (
            "WINDOW_STOP",
            [
                vec![0.0; 6],
                short[..6].to_vec(),
                vec![1.0; 6],
                long[18..].to_vec(),
            ]
            .concat(),
        ),
    ] {
        math_array(&mut out, &format!("{name}_Q40"), "i64", 40, values);
    }
    let alias: [f64; 8] = [
        -0.6, -0.535, -0.33, -0.185, -0.095, -0.041, -0.0142, -0.0037,
    ];
    math_array(
        &mut out,
        "ALIAS_CS_Q40",
        "i64",
        40,
        alias.map(|x| 1.0 / (1.0 + x * x).sqrt()),
    );
    math_array(
        &mut out,
        "ALIAS_CA_Q40",
        "i64",
        40,
        alias.map(|x| x / (1.0 + x * x).sqrt()),
    );
    math_array(
        &mut out,
        "IS_LEFT_Q40",
        "i64",
        40,
        (0..7).map(|i| {
            let x = i as f64 * pi / 12.0;
            x.sin() / (x.sin() + x.cos())
        }),
    );
    math_array(&mut out, "INV_SQRT2_Q40", "i64", 40, [1.0 / 2f64.sqrt()]);
    write(output, out)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn prefix_tree_rejects_collisions_and_incomplete_sources() {
        assert!(tree(&[(0, 1), (1, 1)]).is_ok());
        assert!(tree(&[(0, 1)]).is_err());
        assert!(tree(&[(0, 1), (0, 2), (1, 2)]).is_err());
    }
}
