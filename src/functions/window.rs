use chrono::{NaiveDate, NaiveDateTime, NaiveTime};

pub fn in_window(now: NaiveTime, start: NaiveTime, end: NaiveTime) -> bool {
    if start <= end {
        now >= start && now < end
    } else {
        now >= start || now < end
    }
}
pub fn window_id(now: NaiveDateTime, start: NaiveTime, end: NaiveTime) -> NaiveDate {
    let day = now.date();
    if start > end && now.time() < end {
        day.pred_opt().unwrap()
    } else {
        day
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn boundaries() {
        let s = NaiveTime::from_hms_opt(0, 0, 0).unwrap();
        let e = NaiveTime::from_hms_opt(7, 0, 0).unwrap();
        assert!(in_window(s, s, e));
        assert!(!in_window(e, s, e));
    }
    #[test]
    fn cross_midnight() {
        let s = NaiveTime::from_hms_opt(22, 0, 0).unwrap();
        let e = NaiveTime::from_hms_opt(6, 0, 0).unwrap();
        assert!(in_window(NaiveTime::from_hms_opt(23, 59, 0).unwrap(), s, e));
        assert!(in_window(NaiveTime::from_hms_opt(0, 0, 0).unwrap(), s, e));
    }
}
