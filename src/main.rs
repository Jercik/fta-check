mod analysis_directory;
mod bundled;
mod engine;
mod peer;
mod report;

use std::io::{self, Write};
use std::path::PathBuf;
use std::process::ExitCode;

use analysis_directory::AnalysisDirectory;
use clap::{Parser, error::ErrorKind};

const VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Parser)]
#[command(version = VERSION, about, args_override_self = true)]
struct Cli {
    /// Fail if any FTA score exceeds this positive number
    #[arg(long, default_value = "60", value_name = "number", value_parser = positive_threshold, allow_hyphen_values = true)]
    threshold: f64,

    /// Use this file instead of the nearest fta.json in or above the directory being analyzed
    #[arg(long, value_name = "file", allow_hyphen_values = true)]
    config: Option<PathBuf>,

    /// Show success message when all files pass
    #[arg(short, long)]
    verbose: bool,

    /// Directory to analyze
    #[arg(default_value = ".")]
    directory: PathBuf,
}

fn positive_threshold(value: &str) -> Result<f64, &'static str> {
    let value =
        value.trim_matches(|c: char| c == '\u{feff}' || (c != '\u{85}' && c.is_whitespace()));
    // The npm CLI accepts JavaScript numeric literals, including hexadecimal thresholds.
    let number = if let Some((digits, radix)) = [
        ("0x", 16),
        ("0X", 16),
        ("0o", 8),
        ("0O", 8),
        ("0b", 2),
        ("0B", 2),
    ]
    .iter()
    .find_map(|(prefix, radix)| value.strip_prefix(prefix).map(|digits| (digits, *radix)))
    {
        if digits.is_empty() {
            return Err("Expected a positive number.");
        }
        digits.chars().try_fold(0_f64, |n, digit| {
            digit
                .to_digit(radix)
                .map(|v| n * f64::from(radix) + f64::from(v))
        })
    } else if matches!(value, "Infinity" | "+Infinity") {
        Some(f64::INFINITY)
    } else if value
        .bytes()
        .all(|b| matches!(b, b'0'..=b'9' | b'.' | b'+' | b'-' | b'e' | b'E'))
    {
        value.parse().ok()
    } else {
        None
    };
    number
        .filter(|n| *n > 0.0)
        .ok_or("Expected a positive number.")
}

fn run(cli: Cli) -> Result<ExitCode, String> {
    let binary = peer::resolve()?;
    let directory = AnalysisDirectory::resolve(cli.directory)?;
    let violations = engine::check(&binary, &directory, cli.config.as_deref(), cli.threshold)?;
    let mut stderr = io::BufWriter::new(io::stderr().lock());
    if !violations.is_empty() {
        report::write(&mut stderr, &violations, directory.operand(), cli.threshold)
            .and_then(|()| stderr.flush())
            .map_err(|error| error.to_string())?;
        return Ok(ExitCode::FAILURE);
    }
    if cli.verbose {
        writeln!(
            stderr,
            "All files pass FTA threshold check (threshold: {})",
            report::format_threshold(cli.threshold)
        )
        .and_then(|()| stderr.flush())
        .map_err(|error| error.to_string())?;
    }
    Ok(ExitCode::SUCCESS)
}

fn main() -> ExitCode {
    let cli = match Cli::try_parse() {
        Ok(cli) => cli,
        Err(error) if error.kind() == ErrorKind::DisplayVersion => {
            println!("{VERSION}");
            return ExitCode::SUCCESS;
        }
        Err(error) => {
            let code = if error.use_stderr() {
                ExitCode::from(2)
            } else {
                ExitCode::SUCCESS
            };
            let _ = error.print();
            return code;
        }
    };
    match run(cli) {
        Ok(code) => code,
        Err(error) => {
            eprintln!("Error: {error}");
            ExitCode::from(2)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_scientific_notation_with_whitespace() {
        assert_eq!(positive_threshold(" .5e2 "), Ok(50.0));
    }

    #[test]
    fn parses_hexadecimal() {
        assert_eq!(positive_threshold("0xf"), Ok(15.0));
    }

    #[test]
    fn parses_binary() {
        assert_eq!(positive_threshold("0b10"), Ok(2.0));
    }

    #[test]
    fn parses_octal() {
        assert_eq!(positive_threshold("0O17"), Ok(15.0));
    }

    #[test]
    fn accepts_infinity() {
        assert_eq!(positive_threshold("Infinity"), Ok(f64::INFINITY));
    }

    #[test]
    fn rejects_zero() {
        assert_eq!(positive_threshold("0"), Err("Expected a positive number."));
    }

    #[test]
    fn rejects_negative_numbers() {
        assert_eq!(positive_threshold("-1"), Err("Expected a positive number."));
    }

    #[test]
    fn rejects_nan() {
        assert_eq!(
            positive_threshold("nan"),
            Err("Expected a positive number.")
        );
    }

    #[test]
    fn rejects_short_infinity() {
        assert_eq!(
            positive_threshold("inf"),
            Err("Expected a positive number.")
        );
    }

    #[test]
    fn rejects_hexadecimal_without_digits() {
        assert_eq!(positive_threshold("0x"), Err("Expected a positive number."));
    }

    #[test]
    fn rejects_non_octal_digits() {
        assert_eq!(
            positive_threshold("0o8"),
            Err("Expected a positive number.")
        );
    }

    #[test]
    fn rejects_empty_input() {
        assert_eq!(positive_threshold(""), Err("Expected a positive number."));
    }

    #[test]
    fn rejects_trailing_text() {
        assert_eq!(
            positive_threshold("12junk"),
            Err("Expected a positive number.")
        );
    }
}
