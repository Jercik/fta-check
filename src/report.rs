use serde::Deserialize;
use serde::de::{Deserializer, SeqAccess, Visitor};
use std::fmt;
use std::io::{self, BufReader, Read, Write};
use std::path::{Component, Path, PathBuf};

#[derive(Debug, Deserialize)]
pub struct Violation {
    file_name: String,
    fta_score: f64,
    assessment: String,
    line_count: u64,
    cyclo: u64,
    halstead: Halstead,
}

#[derive(Debug, Deserialize)]
struct Halstead {
    uniq_operators: u64,
    uniq_operands: u64,
    total_operators: u64,
    total_operands: u64,
    volume: f64,
    difficulty: f64,
    bugs: f64,
}

struct AboveThreshold(f64);

impl<'de> Visitor<'de> for AboveThreshold {
    type Value = Vec<Violation>;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("an array of FTA file results")
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut files: A) -> Result<Self::Value, A::Error> {
        let mut violations = Vec::new();
        while let Some(file) = files.next_element::<Violation>()? {
            if file.fta_score > self.0 {
                violations.push(file);
            }
        }
        Ok(violations)
    }
}

pub fn read(reader: impl Read, threshold: f64) -> Result<Vec<Violation>, ReadError> {
    let mut json = serde_json::Deserializer::from_reader(BufReader::new(reader));
    let violations = (&mut json)
        .deserialize_seq(AboveThreshold(threshold))
        .map_err(report_error)?;
    json.end().map_err(report_error)?;
    Ok(violations)
}

#[derive(Debug)]
pub enum ReadError {
    Io(io::Error),
    Invalid(String),
}

impl From<io::Error> for ReadError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

fn report_error(error: serde_json::Error) -> ReadError {
    use serde_json::error::Category;
    match error.classify() {
        Category::Data => ReadError::Invalid(format!("Invalid FTA CLI report: {error}")),
        Category::Io => ReadError::Io(error.into()),
        Category::Eof | Category::Syntax => ReadError::Invalid(format!(
            "FTA CLI printed output that is not JSON: SyntaxError: {error}"
        )),
    }
}

fn display_path(directory: &Path, file_name: &str) -> PathBuf {
    let mut path = PathBuf::new();
    for component in directory.join(file_name).components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir if path.file_name().is_some() => {
                path.pop();
            }
            Component::ParentDir if path.has_root() => {}
            other => path.push(other),
        }
    }
    path
}

pub fn format_threshold(threshold: f64) -> String {
    ryu_js::Buffer::new().format(threshold).to_owned()
}

fn fixed(value: f64) -> String {
    ryu_js::Buffer::new().format_to_fixed(value, 2).to_owned()
}

pub fn write(
    mut out: impl Write,
    violations: &[Violation],
    directory: &Path,
    threshold: f64,
) -> io::Result<()> {
    let threshold = format_threshold(threshold);
    writeln!(out, "\nFTA Score Violations (threshold: {threshold})\n")?;
    for file in violations {
        let path = display_path(directory, &file.file_name);
        let h = &file.halstead;
        writeln!(out, "X {}", path.display())?;
        writeln!(
            out,
            "   FTA Score: {} ({})",
            fixed(file.fta_score),
            file.assessment
        )?;
        writeln!(
            out,
            "   Lines: {} | Cyclomatic Complexity: {}\n",
            file.line_count, file.cyclo
        )?;
        writeln!(out, "   Halstead Metrics:")?;
        writeln!(
            out,
            "   - Unique operators: {} | Unique operands: {}",
            h.uniq_operators, h.uniq_operands
        )?;
        writeln!(
            out,
            "   - Total operators: {} | Total operands: {}",
            h.total_operators, h.total_operands
        )?;
        writeln!(
            out,
            "   - Volume: {} | Difficulty: {}",
            fixed(h.volume),
            fixed(h.difficulty)
        )?;
        writeln!(out, "   - Estimated bugs: {}\n", fixed(h.bugs))?;
    }
    let guidance = include_str!("../assets/refactoring-guidance.txt");
    writeln!(out, "{guidance}")?;
    writeln!(
        out,
        "Found {} file(s) exceeding threshold of {threshold}",
        violations.len()
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn row(name: &str, score: f64) -> serde_json::Value {
        json!({
            "file_name": name, "fta_score": score, "assessment": "OK", "cyclo": 3, "line_count": 18,
            "halstead": {
                "uniq_operators": 4, "uniq_operands": 5, "total_operators": 6, "total_operands": 7,
                "volume": 12.625, "difficulty": 2.675, "bugs": 0.125
            }
        })
    }

    #[test]
    fn reports_only_scores_above_the_threshold_in_input_order() {
        let rows = json!([
            row("z.ts", 75.125),
            row("at.ts", 60.0),
            row("under.ts", 9.0),
            row("a.ts", 70.0)
        ]);
        let violations = read(rows.to_string().as_bytes(), 60.0).unwrap();
        let names: Vec<_> = violations
            .iter()
            .map(|file| file.file_name.as_str())
            .collect();
        assert_eq!(names, ["z.ts", "a.ts"]);
    }

    #[test]
    fn writes_metrics_and_guidance_with_the_original_number_and_path_format() {
        let report = json!([row("sample.ts", 75.125)]);
        let violations = read(report.to_string().as_bytes(), 60.0).unwrap();
        let mut bytes = Vec::new();
        write(&mut bytes, &violations, Path::new("./unused/../src"), 60.0).unwrap();
        let text = String::from_utf8(bytes).unwrap();
        assert!(text.starts_with("\nFTA Score Violations (threshold: 60)\n\n"));
        #[cfg(windows)]
        assert!(text.contains("X src\\sample.ts\n"));
        #[cfg(not(windows))]
        assert!(text.contains("X src/sample.ts\n"));
        assert!(text.contains(
            "   FTA Score: 75.13 (OK)
   Lines: 18 | Cyclomatic Complexity: 3

   Halstead Metrics:
   - Unique operators: 4 | Unique operands: 5
   - Total operators: 6 | Total operands: 7
   - Volume: 12.63 | Difficulty: 2.67
   - Estimated bugs: 0.13

The FTA score",
        ));
        assert!(text.ends_with(
            "or by committing past this check.\n\nFound 1 file(s) exceeding threshold of 60\n"
        ));
    }

    struct UnreadRemainder;

    impl Read for UnreadRemainder {
        fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
            panic!("parser read past a malformed file result")
        }
    }

    #[test]
    fn parses_file_results_before_reading_the_remainder() {
        let reader = b"[{!".as_slice().chain(UnreadRemainder);
        let ReadError::Invalid(error) = read(reader, 60.0).unwrap_err() else {
            panic!("expected invalid JSON")
        };
        assert!(error.starts_with("FTA CLI printed output that is not JSON: SyntaxError:"));
    }

    #[test]
    fn rejects_a_second_json_value_after_the_report() {
        let ReadError::Invalid(error) = read(b"[] []".as_slice(), 60.0).unwrap_err() else {
            panic!("expected invalid JSON")
        };
        assert!(error.contains("trailing characters"));
    }
}
