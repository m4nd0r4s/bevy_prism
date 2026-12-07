//! The Buffers page's table as data (`docs/ux-overhaul-proposal.md` §5.4): the cells of a window of
//! rows, the **format string** that decodes a buffer with no reflection (`f32x3, u32, f32`), the
//! export to CSV and JSON, and "go to row". The page draws these and a test reads them.

use crate::layout::format_field;
use crate::model::FieldLayout;

/// The cells of a window of rows: the header and one `Vec<String>` per row (the first cell is the
/// row's index).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Table {
    /// `#` and the fields' names.
    pub columns: Vec<String>,
    /// The rows.
    pub rows: Vec<Vec<String>>,
}

/// The table of the elements in `bytes` (the first one is row `first`), `stride` bytes apart.
pub fn table(fields: &[FieldLayout], bytes: &[u8], stride: usize, first: u64) -> Table {
    let stride = stride.max(1);
    let mut columns = vec!["#".to_string()];
    columns.extend(fields.iter().map(|f| f.name.clone()));
    let rows = (0..bytes.len() / stride)
        .map(|i| {
            let mut r = vec![(first + i as u64).to_string()];
            r.extend(fields.iter().map(|f| format_field(bytes, i * stride, f)));
            r
        })
        .collect();
    Table { columns, rows }
}

/// A CSV field: quoted when it holds a comma, a quote or a line break.
fn csv_field(s: &str) -> String {
    if s.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}

impl Table {
    /// The table as CSV (RFC 4180): a header line, then a line per row. A vector cell (`1, 2, 3`)
    /// is quoted.
    pub fn to_csv(&self) -> String {
        let mut out = String::new();
        let line = |cells: &[String]| {
            cells
                .iter()
                .map(|c| csv_field(c))
                .collect::<Vec<_>>()
                .join(",")
        };
        out.push_str(&line(&self.columns));
        out.push('\n');
        for r in &self.rows {
            out.push_str(&line(r));
            out.push('\n');
        }
        out
    }

    /// Reads what [`to_csv`](Self::to_csv) wrote.
    pub fn from_csv(text: &str) -> Table {
        let mut rows: Vec<Vec<String>> = Vec::new();
        let mut row: Vec<String> = Vec::new();
        let mut cell = String::new();
        let mut quoted = false;
        let mut chars = text.chars().peekable();
        while let Some(c) = chars.next() {
            match (quoted, c) {
                (true, '"') if chars.peek() == Some(&'"') => {
                    chars.next();
                    cell.push('"');
                }
                (true, '"') => quoted = false,
                (true, c) => cell.push(c),
                (false, '"') => quoted = true,
                (false, ',') => row.push(std::mem::take(&mut cell)),
                (false, '\n') => {
                    row.push(std::mem::take(&mut cell));
                    rows.push(std::mem::take(&mut row));
                }
                (false, '\r') => {}
                (false, c) => cell.push(c),
            }
        }
        if !cell.is_empty() || !row.is_empty() {
            row.push(cell);
            rows.push(row);
        }
        let mut it = rows.into_iter();
        Table {
            columns: it.next().unwrap_or_default(),
            rows: it.collect(),
        }
    }

    /// The table as JSON: an array with an object per row, keyed by column. The index and a scalar
    /// are numbers, a vector is an array of numbers, and what is not a finite number (`NaN`, a
    /// hex dump of a struct) is a string.
    pub fn to_json(&self) -> String {
        fn value(cell: &str) -> String {
            let one = |s: &str| match s.trim().parse::<f64>() {
                Ok(v) if v.is_finite() && !s.trim().is_empty() => s.trim().to_string(),
                _ => format!(
                    "\"{}\"",
                    s.trim().replace('\\', "\\\\").replace('"', "\\\"")
                ),
            };
            let parts: Vec<&str> = cell.split(", ").collect();
            if parts.len() > 1 && parts.iter().all(|p| p.trim().parse::<f64>().is_ok()) {
                format!(
                    "[{}]",
                    parts.iter().map(|p| one(p)).collect::<Vec<_>>().join(", ")
                )
            } else {
                one(cell)
            }
        }
        let rows: Vec<String> = self
            .rows
            .iter()
            .map(|r| {
                let fields: Vec<String> = self
                    .columns
                    .iter()
                    .zip(r)
                    .map(|(c, v)| format!("    \"{}\": {}", c.replace('"', "\\\""), value(v)))
                    .collect();
                format!("  {{\n{}\n  }}", fields.join(",\n"))
            })
            .collect();
        format!("[\n{}\n]\n", rows.join(",\n"))
    }
}

/// The fields a format string describes: `f32`, `u32` or `i32`, with `x2`, `x3` or `x4` for a
/// vector, separated by commas (`f32x3, u32, f32`). The fields are packed one after the other with
/// no padding (the raw mode of a graphics debugger), and named `a`, `b`, `c`, ...
///
/// Returns the fields and the stride (the sum of their sizes).
pub fn parse_format(s: &str) -> Result<(Vec<FieldLayout>, u64), String> {
    let mut fields = Vec::new();
    let mut offset = 0u64;
    for (i, part) in s.split(',').map(str::trim).enumerate() {
        if part.is_empty() {
            return Err("an empty field: write `f32x3, u32`".into());
        }
        let (scalar, n) = match part.split_once('x') {
            Some((sc, n)) => (
                sc,
                n.parse::<u64>()
                    .ok()
                    .filter(|n| (2..=4).contains(n))
                    .ok_or_else(|| format!("`{part}`: the width after `x` is 2, 3 or 4"))?,
            ),
            None => (part, 1),
        };
        if !matches!(scalar, "f32" | "u32" | "i32") {
            return Err(format!("`{part}`: the types are f32, u32 and i32"));
        }
        let ty = if n == 1 {
            scalar.to_string()
        } else {
            format!("vec{n}<{scalar}>")
        };
        let size = 4 * n;
        fields.push(FieldLayout {
            name: ((b'a' + (i % 26) as u8) as char).to_string(),
            ty,
            offset,
            size,
        });
        offset += size;
    }
    if fields.is_empty() {
        return Err("write the fields: `f32x3, u32`".into());
    }
    Ok((fields, offset))
}

/// "Go to row": reads a row number (`1,024` and `1_024` are fine) and clamps it to the buffer.
/// `None` for text that is not a number, or an empty buffer.
pub fn go_to(text: &str, len: u64) -> Option<u64> {
    let n: u64 = text.trim().replace([',', '_'], "").parse().ok()?;
    len.checked_sub(1).map(|last| n.min(last))
}

/// Which chunk of rows to read around row `row` so that it shows: the window of `visible` rows
/// that starts a quarter of the way above it (clamped to the buffer).
pub fn window_for(row: u64, visible: u64, len: u64) -> u64 {
    row.saturating_sub(visible / 4)
        .min(len.saturating_sub(visible))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bytes(vals: &[f32]) -> Vec<u8> {
        vals.iter().flat_map(|v| v.to_le_bytes()).collect()
    }

    fn fields() -> Vec<FieldLayout> {
        parse_format("f32x3, u32, f32").unwrap().0
    }

    fn sample() -> Table {
        let mut b = bytes(&[1.0, 2.5, -3.0]);
        b.extend(7u32.to_le_bytes());
        b.extend(0.5f32.to_le_bytes());
        b.extend(bytes(&[0.25, f32::NAN, 8.0]));
        b.extend(9u32.to_le_bytes());
        b.extend(f32::INFINITY.to_le_bytes());
        table(&fields(), &b, 20, 100)
    }

    #[test]
    fn the_format_string_is_packed_and_typed() {
        let (f, stride) = parse_format("f32x3, u32, f32").unwrap();
        assert_eq!(stride, 20);
        let shape: Vec<(&str, u64, &str)> = f
            .iter()
            .map(|f| (f.name.as_str(), f.offset, f.ty.as_str()))
            .collect();
        assert_eq!(
            shape,
            [("a", 0, "vec3<f32>"), ("b", 12, "u32"), ("c", 16, "f32")]
        );
        assert!(parse_format("f64").is_err());
        assert!(parse_format("f32x5").is_err());
        assert!(parse_format("f32,,u32").is_err());
        assert!(parse_format("").is_err());
    }

    #[test]
    fn the_table_decodes_the_bytes() {
        let t = sample();
        assert_eq!(t.columns, ["#", "a", "b", "c"]);
        assert_eq!(t.rows.len(), 2);
        assert_eq!(t.rows[0], ["100", "1, 2.5, -3", "7", "0.5"]);
        assert_eq!(t.rows[1], ["101", "0.25, NaN, 8", "9", "inf"]);
    }

    #[test]
    fn csv_round_trips() {
        let t = sample();
        let csv = t.to_csv();
        assert!(
            csv.starts_with("#,a,b,c\n100,\"1, 2.5, -3\",7,0.5\n"),
            "{csv}"
        );
        assert_eq!(Table::from_csv(&csv), t);
        // A quote and a line break survive too.
        let odd = Table {
            columns: vec!["x".into(), "y".into()],
            rows: vec![vec!["a \"b\"".into(), "c\nd".into()]],
        };
        assert_eq!(Table::from_csv(&odd.to_csv()), odd);
    }

    #[test]
    fn json_round_trips_the_numbers() {
        let t = sample();
        let v: serde_json::Value = serde_json::from_str(&t.to_json()).unwrap();
        let rows = v.as_array().unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0]["#"].as_u64(), Some(100));
        let a: Vec<f64> = rows[0]["a"]
            .as_array()
            .unwrap()
            .iter()
            .map(|x| x.as_f64().unwrap())
            .collect();
        assert_eq!(a, [1.0, 2.5, -3.0]);
        assert_eq!(rows[0]["b"].as_u64(), Some(7));
        assert_eq!(rows[0]["c"].as_f64(), Some(0.5));
        // What is not a finite number is a string.
        assert_eq!(rows[1]["c"], "inf");
        assert_eq!(rows[1]["a"][0].as_f64(), Some(0.25));
        assert_eq!(rows[1]["a"][1], "NaN");
    }

    #[test]
    fn go_to_clamps_and_reads_separators() {
        assert_eq!(go_to("1,024", 5000), Some(1024));
        assert_eq!(go_to(" 9999999 ", 5000), Some(4999));
        assert_eq!(go_to("abc", 5000), None);
        assert_eq!(go_to("3", 0), None);
        assert_eq!(window_for(1000, 16, 5000), 996);
        assert_eq!(window_for(2, 16, 5000), 0);
        assert_eq!(window_for(4999, 16, 5000), 4984);
    }
}
