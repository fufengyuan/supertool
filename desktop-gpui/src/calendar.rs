//! 万年历纯日期计算：对齐原版 PerpetualCalendar.vue（周日为一周起始，周表头 日一二三四五六）。

use chrono::{Datelike, NaiveDate};

pub const WEEK_DAYS: [&str; 7] = ["日", "一", "二", "三", "四", "五", "六"];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DayCell {
    pub date: NaiveDate,
    pub day: u32,
    pub is_today: bool,
    pub is_weekend: bool,
    pub lunar_label: String,
    pub is_holiday: bool,
    pub holiday_label: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MonthCalendar {
    pub month: u32,
    pub label: String,
    pub is_current_month: bool,
    /// 长度恒为 7 的倍数；非当月补位为 None（留空，不串下月日期）。
    pub cells: Vec<Option<DayCell>>,
}

pub fn build_year_calendar(year: i32, today: NaiveDate) -> Vec<MonthCalendar> {
    (1..=12u32)
        .map(|m| {
            let first = NaiveDate::from_ymd_opt(year, m, 1).expect("valid first day");
            let start_offset = first.weekday().num_days_from_sunday() as usize;
            let days_in_month = if m == 12 {
                31
            } else {
                (NaiveDate::from_ymd_opt(year, m + 1, 1).unwrap() - first).num_days() as u32
            };
            let mut cells: Vec<Option<DayCell>> = Vec::new();
            for _ in 0..start_offset {
                cells.push(None);
            }
            for d in 1..=days_in_month {
                let date = NaiveDate::from_ymd_opt(year, m, d).unwrap();
                let wd = date.weekday().num_days_from_sunday();
                let lunar = super::lunar::lookup_lunar(date);
                let lunar_label = lunar.as_ref().map(|l| {
                    if !l.holiday.is_empty() && l.holiday != "法定假日" {
                        l.holiday.clone()
                    } else if !l.jie_qi.is_empty() {
                        l.jie_qi.clone()
                    } else if l.lunar_day == "初一" {
                        l.lunar_month.clone()
                    } else {
                        l.lunar_day.clone()
                    }
                }).unwrap_or_default();
                let is_holiday = lunar.as_ref().map(|l| l.is_holiday).unwrap_or(false);
                let holiday_label = lunar.as_ref().map(|l| l.holiday.clone()).unwrap_or_default();
                cells.push(Some(DayCell {
                    date,
                    day: d,
                    is_today: date == today,
                    is_weekend: wd == 0 || wd == 6,
                    lunar_label,
                    is_holiday,
                    holiday_label,
                }));
            }
            while cells.len() % 7 != 0 {
                cells.push(None);
            }
            MonthCalendar {
                month: m,
                label: format!("{} 月", m),
                is_current_month: today.year() == year && today.month() == m,
                cells,
            }
        })
        .collect()
}

#[allow(dead_code)]
pub fn now_year_and_today() -> (i32, NaiveDate) {
    let now = chrono::Local::now();
    (now.year(), now.date_naive())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn leap_year_feb_2024_has_29_days_and_no_cross_month() {
        let cal = build_year_calendar(2024, NaiveDate::from_ymd_opt(2024, 2, 29).unwrap());
        assert_eq!(cal.len(), 12);
        let feb = &cal[1];
        assert_eq!(feb.cells.iter().flatten().count(), 29);
        assert!(feb.cells.len() % 7 == 0);
        let non_none_first = feb.cells.iter().position(|c| c.is_some()).unwrap();
        assert_eq!(feb.cells[non_none_first].as_ref().unwrap().day, 1, "补位后第一格是 1 号，不串上月");
        let last_day_pos = feb.cells.iter().rposition(|c| c.is_some()).unwrap();
        assert_eq!(feb.cells[last_day_pos].as_ref().unwrap().day, 29);
        assert!(feb.cells[last_day_pos + 1..].iter().all(|c| c.is_none()));
        assert!(feb.cells.iter().flatten().any(|c| c.is_today && c.day == 29));
    }

    #[test]
    fn date_2026_12_28_column_matches_sunday_start_and_year_switch() {
        let today = NaiveDate::from_ymd_opt(2026, 12, 28).unwrap();
        let cal = build_year_calendar(2026, today);
        let dec = &cal[11];
        let pos = dec.cells.iter().position(|c| c.as_ref().map(|d| d.day == 28).unwrap_or(false)).unwrap();
        assert_eq!(pos % 7, today.weekday().num_days_from_sunday() as usize);
        assert_eq!(pos % 7, 1, "2026-12-28 是周一，周日为第一列时在第 1 列");
        assert!(dec.cells[pos].as_ref().unwrap().is_today);
        assert_eq!(dec.month, 12);

        let cal2027 = build_year_calendar(2027, today);
        assert_eq!(cal2027.len(), 12);
        assert!(cal2027.iter().flat_map(|m| m.cells.iter().flatten()).all(|c| !c.is_today), "切到 2027 年今天高亮不残留");
    }

    #[test]
    fn day_cell_carries_exact_date_for_almanac_lookup() {
        let today = NaiveDate::from_ymd_opt(2026, 12, 29).unwrap();
        let cal = build_year_calendar(2026, today);
        let dec = &cal[11];
        let cell = dec.cells.iter().flatten().find(|c| c.day == 29).unwrap();
        assert_eq!(cell.date, today, "点击日期格必须拿到对应公历日期");
        let al = crate::lunar::lookup_almanac(cell.date).unwrap();
        assert_eq!(al.lunar_str, "农历二〇二六年 冬月廿一");
        assert_eq!(al.day_gan_zhi, "丁丑");
    }
}
