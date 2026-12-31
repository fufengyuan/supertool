//! 纯 Rust 万年历农历/节气/节日查询：数据由 `scripts/gen_lunar_data.mjs` 从项目已有
//! `lunar-javascript` 离线导出为 `assets/lunar_data.bin`（1970–2050 逐日 4 字节）。
//! 避免引入在线接口或额外 Rust crate，保证 GPUI Lite 单二进制离线可用。

use chrono::{Datelike, NaiveDate};

const START_YEAR: i32 = 1970;
const END_YEAR: i32 = 2050;
const START_DATE: NaiveDate = NaiveDate::from_ymd_opt(START_YEAR, 1, 1).unwrap();
const RECORD_BYTES: usize = 4;
static LUNAR_DATA: &[u8] = include_bytes!("../assets/lunar_data.bin");

const LUNAR_MONTHS: [&str; 12] = ["正", "二", "三", "四", "五", "六", "七", "八", "九", "十", "冬", "腊"];
const LUNAR_DAYS: [&str; 30] = [
    "初一", "初二", "初三", "初四", "初五", "初六", "初七", "初八", "初九", "初十",
    "十一", "十二", "十三", "十四", "十五", "十六", "十七", "十八", "十九", "二十",
    "廿一", "廿二", "廿三", "廿四", "廿五", "廿六", "廿七", "廿八", "廿九", "三十",
];
const JIEQI: [&str; 24] = [
    "小寒", "大寒", "立春", "雨水", "惊蛰", "春分", "清明", "谷雨", "立夏", "小满", "芒种", "夏至",
    "小暑", "大暑", "立秋", "处暑", "白露", "秋分", "寒露", "霜降", "立冬", "小雪", "大雪", "冬至",
];
const HOLIDAYS: [&str; 11] = [
    "", "春节", "元宵节", "清明节", "劳动节", "端午节", "中秋节", "重阳节", "元旦", "国庆节", "法定假日",
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DayLunar {
    /// 农历日中文，如「廿一」
    pub lunar_day: String,
    /// 农历月中文，如「冬月」「闰五月」
    pub lunar_month: String,
    /// 完整农历，如「冬月廿一」
    pub lunar_str: String,
    /// 节气（当天有节气时非空）
    pub jie_qi: String,
    /// 节日 / 法定假日（当天有时非空）
    pub holiday: String,
    /// 是否法定休假日或传统节日（用于底色高亮）
    pub is_holiday: bool,
}

pub fn lookup_lunar(date: NaiveDate) -> Option<DayLunar> {
    if date.year() < START_YEAR || date.year() > END_YEAR {
        return None;
    }
    let offset = (date - START_DATE).num_days() as usize;
    let base = offset * RECORD_BYTES;
    let rec = LUNAR_DATA.get(base..base + RECORD_BYTES)?;
    let day = rec[0] as usize;
    let month_raw = rec[1];
    let is_leap = month_raw & 0x80 != 0;
    let month = (month_raw & 0x7f) as usize;
    let jq = rec[2] as usize;
    let hol = rec[3] as usize;
    let day_cn = LUNAR_DAYS.get(day.saturating_sub(1)).copied().unwrap_or("");
    let month_cn = LUNAR_MONTHS.get(month.saturating_sub(1)).copied().unwrap_or("");
    let lunar_month = if is_leap { format!("闰{}月", month_cn) } else { format!("{}月", month_cn) };
    let jie_qi = if jq > 0 { JIEQI.get(jq - 1).copied().unwrap_or("").to_string() } else { String::new() };
    let holiday = HOLIDAYS.get(hol).copied().unwrap_or("").to_string();
    Some(DayLunar {
        lunar_day: day_cn.to_string(),
        lunar_month: lunar_month.clone(),
        lunar_str: format!("{}{}", lunar_month, day_cn),
        jie_qi,
        holiday: holiday.clone(),
        is_holiday: hol > 0 || day == 1,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lunar_data_covers_1970_to_2050_with_expected_samples() {
        assert_eq!(LUNAR_DATA.len() / RECORD_BYTES, 29585);
        let d = lookup_lunar(NaiveDate::from_ymd_opt(2026, 12, 29).unwrap()).unwrap();
        assert_eq!(d.lunar_str, "冬月廿一", "2026-12-29 农历冬月廿一");
        assert_eq!(d.lunar_day, "廿一");
        let new_year = lookup_lunar(NaiveDate::from_ymd_opt(2026, 1, 1).unwrap()).unwrap();
        assert_eq!(new_year.holiday, "元旦");
        assert!(new_year.is_holiday);
        let qingming = lookup_lunar(NaiveDate::from_ymd_opt(2026, 4, 5).unwrap()).unwrap();
        assert_eq!(qingming.jie_qi, "清明");
        assert!(lookup_lunar(NaiveDate::from_ymd_opt(1969, 12, 31).unwrap()).is_none());
        assert!(lookup_lunar(NaiveDate::from_ymd_opt(2051, 1, 1).unwrap()).is_none());
    }
}
