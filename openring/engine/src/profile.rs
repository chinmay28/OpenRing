//! The profile the ring keeps (`user_information`, `0x5c`): age, weight,
//! sex and height, as upstream decodes them (inferred fields; a freshly reset
//! ring holds firmware defaults). The newest one stored is the profile.

use serde::Serialize;
use serde_json::Value;

use crate::nights::EventRow;

const TAG_USER: u8 = 0x5c;

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Profile {
    /// Years; `None` when unset (0).
    pub age: Option<f64>,
    pub weight_kg: Option<f64>,
    pub height_cm: Option<f64>,
    /// `M`, `F`, or `None` when unspecified.
    pub sex: Option<char>,
}

impl Profile {
    /// The newest profile in `rows` (capture order), if any.
    pub fn latest(rows: &[EventRow]) -> Option<Profile> {
        rows.iter()
            .rev()
            .filter(|r| r.1 == TAG_USER)
            .find_map(|r| serde_json::from_str::<Value>(&r.2).ok())
            .map(|v| Profile::of(&v))
    }

    fn of(v: &Value) -> Profile {
        let positive = |k: &str| v.get(k).and_then(Value::as_f64).filter(|x| *x > 0.0);
        Profile {
            age: positive("age_years"),
            weight_kg: positive("weight_kg"),
            height_cm: positive("height_cm"),
            sex: match v.get("sex_code").and_then(Value::as_i64) {
                Some(0) => Some('M'),
                Some(1) => Some('F'),
                _ => None,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_newest_profile_with_unset_fields_as_none() {
        let row = |v: Value| (0, TAG_USER, v.to_string(), 0);
        assert_eq!(Profile::latest(&[]), None);
        let rows = vec![
            row(json!({"age_years": 40, "weight_kg": 75, "sex_code": 2, "height_cm": 176})),
            row(json!({"age_years": 0, "weight_kg": 80, "sex_code": 1, "height_cm": 0})),
        ];
        assert_eq!(
            Profile::latest(&rows),
            Some(Profile {
                age: None,
                weight_kg: Some(80.0),
                height_cm: None,
                sex: Some('F')
            })
        );
    }
}
