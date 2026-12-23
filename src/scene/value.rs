//! Reads the loose way in which wallpapers write numbers: `0.5`, `"0.5"`, `true` or `"1 0 0.5"`.

use serde_json::Value;

/// Up to four numbers.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Few {
    pub x: [f32; 4],
    pub n: usize,
}

impl Few {
    pub fn one(self) -> Option<f32> {
        (self.n > 0).then_some(self.x[0])
    }

    /// Three numbers. A single one counts for all of them.
    pub fn three(self, usual: [f32; 3]) -> [f32; 3] {
        match self.n {
            0 => usual,
            1 => [self.x[0]; 3],
            _ => [self.x[0], self.x[1], self.x[2]],
        }
    }
}

fn each(v: &Value, mut take: impl FnMut(f32)) {
    match v {
        Value::Number(n) => take(n.as_f64().unwrap_or(0.) as f32),
        Value::Bool(b) => take(f32::from(u8::from(*b))),
        Value::String(s) => s
            .split_whitespace()
            .filter_map(|x| x.parse().ok())
            .filter(|x: &f32| x.is_finite())
            .for_each(take),
        _ => {}
    }
}

pub fn numbers(v: &Value) -> Vec<f32> {
    let mut all = Vec::new();
    each(v, |x| all.push(x));
    all
}

pub fn few(v: &Value) -> Few {
    let mut f = Few::default();
    each(v, |x| {
        if f.n < 4 {
            f.x[f.n] = x;
            f.n += 1;
        }
    });
    f
}

pub fn number(v: &Value, usual: f32) -> f32 {
    few(v).one().unwrap_or(usual)
}

pub fn three(v: &Value, usual: [f32; 3]) -> [f32; 3] {
    few(v).three(usual)
}

/// Whether a value means yes. Missing ones do.
pub fn yes(v: &Value) -> bool {
    match v {
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64() != Some(0.),
        Value::String(s) => !matches!(s.as_str(), "" | "0" | "false"),
        _ => true,
    }
}

/// The items of a list, or nothing.
pub fn list(v: &Value) -> &[Value] {
    v.as_array().map_or(&[], |a| a)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn numbers_in_any_form() {
        assert_eq!(numbers(&json!("1 -0.5  2")), [1., -0.5, 2.]);
        assert_eq!(numbers(&json!("NaN inf x 3")), [3.]);
        assert_eq!(
            (number(&json!(true), 5.), number(&json!(null), 5.)),
            (1., 5.)
        );
        assert_eq!(three(&json!(2), [0.; 3]), [2.; 3]);
        assert_eq!(three(&json!("1 2"), [9.; 3]), [1., 2., 0.]);
        assert_eq!(few(&json!("1 2 3 4 5")).n, 4);
        let no = [json!(false), json!(0), json!("0"), json!("false")];
        assert!(no.iter().all(|v| !yes(v)) && yes(&json!(null)) && yes(&json!("1")));
    }
}
