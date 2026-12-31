//! 纯 Rust 万年历农历/节气/节日查询：数据由 `scripts/gen_lunar_data.mjs` 从项目已有
//! `lunar-javascript` 离线导出为 `assets/lunar_data.bin`（1970–2050 逐日 4 字节）。
//! 避免引入在线接口或额外 Rust crate，保证 GPUI Lite 单二进制离线可用。

use chrono::{Datelike, NaiveDate};

const START_YEAR: i32 = 1970;
const END_YEAR: i32 = 2050;
const START_DATE: NaiveDate = NaiveDate::from_ymd_opt(START_YEAR, 1, 1).unwrap();
const RECORD_BYTES: usize = 4;
static LUNAR_DATA: &[u8] = include_bytes!("../assets/lunar_data.bin");

/// 完整黄历离线表（`scripts/gen_almanac_data.mjs` 由项目 lunar-javascript 导出），
/// 字段与 `PerpetualCalendar.vue::buildAlmanac` 一致，供点击日期时懒算弹窗展示。
static ALMANAC_DATA: &[u8] = include_bytes!("../assets/almanac_data.bin");
const ALMANAC_MAGIC: &[u8; 4] = b"LALM";
const ALMANAC_VERSION: u16 = 1;
const ALMANAC_FIELDS: usize = 32;
const ALMANAC_TEXT_FIELDS: usize = 19;
const ALMANAC_TIME_COUNT: usize = 13;
/// lunar.getTimes() 返回 13 个时辰（含早/晚子时），与原版一一对应。
pub const ALMANAC_TIME_LABELS: [&str; 13] = [
    "子时", "丑时", "寅时", "卯时", "辰时", "巳时", "午时", "未时", "申时", "酉时", "戌时", "亥时", "子时",
];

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

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AlmanacInfo {
    pub solar_str: String,
    pub lunar_str: String,
    pub year_gan_zhi: String,
    pub month_gan_zhi: String,
    pub day_gan_zhi: String,
    pub zodiac: String,
    pub constellation: String,
    pub na_yin: String,
    pub pengzu: String,
    pub chong_sha: String,
    pub gods_xi: String,
    pub gods_fu: String,
    pub gods_cai: String,
    pub xiu: String,
    pub xiu_luck: String,
    pub jie_qi: String,
    pub festivals: String,
    /// 宜（顿号分隔；空串时原版显示「诸事不宜」）
    pub yi: String,
    /// 忌（顿号分隔；空串时原版显示「无忌」）
    pub ji: String,
    /// 13 个时辰吉凶，顺序与 `ALMANAC_TIME_LABELS` 一致
    pub time_luck: Vec<String>,
}

fn read_u16(buf: &[u8], off: usize) -> Option<u16> {
    let b = buf.get(off..off + 2)?;
    Some(u16::from_le_bytes([b[0], b[1]]))
}

fn read_u32(buf: &[u8], off: usize) -> Option<u32> {
    let b = buf.get(off..off + 4)?;
    Some(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

static POOL_OFFSETS: std::sync::OnceLock<Vec<usize>> = std::sync::OnceLock::new();

fn pool_offsets(pool: &[u8]) -> &Vec<usize> {
    POOL_OFFSETS.get_or_init(|| {
        let mut out = Vec::new();
        let mut p = 0usize;
        while p + 2 <= pool.len() {
            let len = u16::from_le_bytes([pool[p], pool[p + 1]]) as usize;
            out.push(p + 2);
            p += 2 + len;
            if p > pool.len() {
                break;
            }
        }
        out
    })
}

fn pool_string(pool: &[u8], idx: u16) -> String {
    if idx == 0 {
        return String::new();
    }
    let Some(&start) = pool_offsets(pool).get(idx as usize - 1) else {
        return String::new();
    };
    let len = u16::from_le_bytes([pool[start - 2], pool[start - 1]]) as usize;
    pool.get(start..start + len)
        .map(|b| String::from_utf8_lossy(b).into_owned())
        .unwrap_or_default()
}

/// 查询单日完整黄历（1970–2050）；文件头/记录长度校验失败或越界返回 None。
pub fn lookup_almanac(date: NaiveDate) -> Option<AlmanacInfo> {
    if date.year() < START_YEAR || date.year() > END_YEAR {
        return None;
    }
    let header = ALMANAC_DATA.get(0..16)?;
    if header.get(0..4)? != ALMANAC_MAGIC
        || read_u16(header, 4)? != ALMANAC_VERSION
        || read_u16(header, 6)? as usize != ALMANAC_FIELDS
        || read_u32(header, 8)? != 29585
    {
        return None;
    }
    let pool_len = read_u32(header, 12)? as usize;
    let pool = ALMANAC_DATA.get(16..16 + pool_len)?;
    let offset = (date - START_DATE).num_days() as usize;
    let rec_len = ALMANAC_FIELDS * 2;
    let base = 16 + pool_len + offset * rec_len;
    let rec = ALMANAC_DATA.get(base..base + rec_len)?;
    let get = |i: usize| -> String { pool_string(pool, read_u16(rec, i * 2).unwrap_or(0)) };
    let mut time_luck = Vec::with_capacity(ALMANAC_TIME_COUNT);
    for i in 0..ALMANAC_TIME_COUNT {
        time_luck.push(get(ALMANAC_TEXT_FIELDS + i));
    }
    Some(AlmanacInfo {
        solar_str: get(0),
        lunar_str: get(1),
        year_gan_zhi: get(2),
        month_gan_zhi: get(3),
        day_gan_zhi: get(4),
        zodiac: get(5),
        constellation: get(6),
        na_yin: get(7),
        pengzu: get(8),
        chong_sha: get(9),
        gods_xi: get(10),
        gods_fu: get(11),
        gods_cai: get(12),
        xiu: get(13),
        xiu_luck: get(14),
        jie_qi: get(15),
        festivals: get(16),
        yi: get(17),
        ji: get(18),
        time_luck,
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

    #[test]
    fn almanac_matches_original_lunar_javascript_sample() {
        let a = lookup_almanac(NaiveDate::from_ymd_opt(2026, 12, 29).unwrap()).unwrap();
        assert_eq!(a.solar_str, "2026年12月29日 星期二");
        assert_eq!(a.lunar_str, "农历二〇二六年 冬月廿一");
        assert_eq!(a.year_gan_zhi, "丙午");
        assert_eq!(a.month_gan_zhi, "庚子");
        assert_eq!(a.day_gan_zhi, "丁丑");
        assert_eq!(a.zodiac, "马");
        assert_eq!(a.constellation, "摩羯");
        assert_eq!(a.na_yin, "涧下水");
        assert_eq!(a.pengzu, "丁不剃头头必生疮 丑不冠带主不还乡");
        assert_eq!(a.chong_sha, "(辛未)羊 煞东");
        assert_eq!(a.gods_xi, "正南");
        assert_eq!(a.gods_fu, "东南");
        assert_eq!(a.gods_cai, "西南");
        assert_eq!(a.xiu, "觜");
        assert_eq!(a.xiu_luck, "凶");
        assert!(a.yi.contains("订盟") && a.yi.contains("纳采"));
        assert!(a.ji.contains("破土") && a.ji.contains("安葬"));
        assert_eq!(a.time_luck.len(), ALMANAC_TIME_LABELS.len());
        assert_eq!(a.time_luck[0], "凶");
        assert_eq!(a.time_luck[2], "吉");
    }

    #[test]
    fn almanac_festivals_and_jieqi_and_bounds() {
        let ny = lookup_almanac(NaiveDate::from_ymd_opt(2026, 1, 1).unwrap()).unwrap();
        assert_eq!(ny.festivals, "元旦节");
        assert!(ny.yi.contains("入宅"));
        let spring = lookup_almanac(NaiveDate::from_ymd_opt(2026, 2, 17).unwrap()).unwrap();
        assert_eq!(spring.lunar_str, "农历二〇二六年 正月初一");
        assert_eq!(spring.festivals, "春节");
        let qingming = lookup_almanac(NaiveDate::from_ymd_opt(2026, 4, 5).unwrap()).unwrap();
        assert_eq!(qingming.jie_qi, "清明");
        assert!(lookup_almanac(NaiveDate::from_ymd_opt(1969, 12, 31).unwrap()).is_none());
        assert!(lookup_almanac(NaiveDate::from_ymd_opt(2051, 1, 1).unwrap()).is_none());
    }
}
