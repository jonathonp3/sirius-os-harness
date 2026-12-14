//! Deterministic calculator and date arithmetic for agent tools.

use anyhow::{bail, Context, Result};
use chrono::{Duration, NaiveDate};

pub fn evaluate(expression: &str) -> Result<f64> {
    if expression.len() > 2_000 {
        bail!("expression is too long");
    }
    let mut parser = Parser {
        input: expression.as_bytes(),
        position: 0,
    };
    let value = parser.expression()?;
    parser.whitespace();
    if parser.position != parser.input.len() {
        bail!("unexpected character at byte {}", parser.position);
    }
    if !value.is_finite() {
        bail!("result is not finite");
    }
    Ok(value)
}

struct Parser<'a> {
    input: &'a [u8],
    position: usize,
}

impl<'a> Parser<'a> {
    fn whitespace(&mut self) {
        while self.position < self.input.len() && self.input[self.position].is_ascii_whitespace() {
            self.position += 1;
        }
    }

    fn peek(&mut self) -> Option<u8> {
        self.whitespace();
        self.input.get(self.position).copied()
    }

    fn take(&mut self, expected: u8) -> bool {
        if self.peek() == Some(expected) {
            self.position += 1;
            true
        } else {
            false
        }
    }

    fn expression(&mut self) -> Result<f64> {
        let mut value = self.term()?;
        loop {
            if self.take(b'+') {
                value += self.term()?;
            } else if self.take(b'-') {
                value -= self.term()?;
            } else {
                break;
            }
        }
        Ok(value)
    }

    fn term(&mut self) -> Result<f64> {
        let mut value = self.power()?;
        loop {
            if self.take(b'*') {
                value *= self.power()?;
            } else if self.peek() == Some(b'/') && self.input.get(self.position + 1) == Some(&b'/')
            {
                self.position += 2;
                let divisor = self.power()?;
                if divisor == 0.0 {
                    bail!("division by zero");
                }
                value = (value / divisor).floor();
            } else if self.take(b'/') {
                let divisor = self.power()?;
                if divisor == 0.0 {
                    bail!("division by zero");
                }
                value /= divisor;
            } else if self.take(b'%') {
                let divisor = self.power()?;
                if divisor == 0.0 {
                    bail!("modulo by zero");
                }
                value %= divisor;
            } else {
                break;
            }
        }
        Ok(value)
    }

    fn power(&mut self) -> Result<f64> {
        let base = self.unary()?;
        if self.take(b'^') {
            Ok(base.powf(self.power()?))
        } else {
            Ok(base)
        }
    }

    fn unary(&mut self) -> Result<f64> {
        if self.take(b'+') {
            self.unary()
        } else if self.take(b'-') {
            Ok(-self.unary()?)
        } else {
            self.primary()
        }
    }

    fn primary(&mut self) -> Result<f64> {
        self.whitespace();
        if self.take(b'(') {
            let value = self.expression()?;
            if !self.take(b')') {
                bail!("missing closing parenthesis");
            }
            return Ok(value);
        }
        let start = self.position;
        while self.position < self.input.len()
            && (self.input[self.position].is_ascii_digit() || self.input[self.position] == b'.')
        {
            self.position += 1;
        }
        if start == self.position {
            bail!("expected a number at byte {}", self.position);
        }
        let text = std::str::from_utf8(&self.input[start..self.position])
            .context("number is not UTF-8")?;
        text.parse::<f64>()
            .with_context(|| format!("invalid number `{text}`"))
    }
}

pub fn date_math(date: &str, days: i64, show_weekday: bool) -> Result<String> {
    let start = NaiveDate::parse_from_str(date.trim(), "%Y-%m-%d")
        .with_context(|| format!("invalid date `{date}`; use YYYY-MM-DD"))?;
    let result = start
        .checked_add_signed(Duration::days(days))
        .context("date overflow")?;
    Ok(if show_weekday {
        format!("{} ({})", result.format("%Y-%m-%d"), result.format("%A"))
    } else {
        result.format("%Y-%m-%d").to_string()
    })
}

pub fn weekday_math(weekday: &str, days: i64) -> Result<String> {
    let base = NaiveDate::from_ymd_opt(2024, 1, 1).context("base date")?; // Monday
    let target = match weekday.trim().to_ascii_lowercase().as_str() {
        "monday" => 0,
        "tuesday" => 1,
        "wednesday" => 2,
        "thursday" => 3,
        "friday" => 4,
        "saturday" => 5,
        "sunday" => 6,
        _ => bail!("weekday must be a full English day name"),
    };
    let result = base
        .checked_add_signed(Duration::days(target + days))
        .context("weekday overflow")?;
    Ok(result.format("%A").to_string())
}

pub fn days_between(start: &str, end: &str) -> Result<i64> {
    let start =
        NaiveDate::parse_from_str(start.trim(), "%Y-%m-%d").context("invalid start date")?;
    let end = NaiveDate::parse_from_str(end.trim(), "%Y-%m-%d").context("invalid end date")?;
    Ok((end - start).num_days())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arithmetic() {
        assert_eq!(evaluate("2 + 3 * 4").unwrap(), 14.0);
        assert_eq!(evaluate("(2 + 3) * 4").unwrap(), 20.0);
        assert_eq!(evaluate("2 ^ 3 ^ 2").unwrap(), 512.0);
        assert_eq!(evaluate("(144 // 11) * 10").unwrap(), 130.0);
        assert_eq!(evaluate("-5 + 2").unwrap(), -3.0);
        assert!(evaluate("1 / 0").is_err());
    }

    #[test]
    fn weekday_arithmetic() {
        assert_eq!(weekday_math("Monday", 30).unwrap(), "Wednesday");
        assert_eq!(weekday_math("Friday", 3).unwrap(), "Monday");
        assert!(weekday_math("Funday", 1).is_err());
    }

    #[test]
    fn date_arithmetic() {
        assert_eq!(date_math("2026-11-29", 1, false).unwrap(), "2026-11-30");
        assert!(date_math("2026-11-29", 1, true).unwrap().contains("Monday"));
        assert_eq!(days_between("2026-11-29", "2026-12-01").unwrap(), 2);
    }
}
