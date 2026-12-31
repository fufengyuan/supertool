// 从项目已有 lunar-javascript 离线导出 1970–2050 逐日完整黄历，供 GPUI Lite 纯 Rust 内嵌。
// 字段与 src/views/dashboard/components/PerpetualCalendar.vue::buildAlmanac 逐项一致，
// 不使用在线接口、不造简化文案。
// 用法：node desktop-gpui/scripts/gen_almanac_data.mjs [out.bin]
import fs from 'node:fs';
import { createRequire } from 'node:module';

const require = createRequire(import.meta.url);
const LunarJS = require('lunar-javascript');

const START = Date.UTC(1970, 0, 1);
const END = Date.UTC(2050, 11, 31);
const DAY = 86400000;
const WEEK = ['日', '一', '二', '三', '四', '五', '六'];
const FIELDS = 32; // 19 文本字段索引 + 13 时辰吉凶索引

// 字符串池：索引 0 表示空串，1..N 按首次出现顺序编号。
const pool = new Map();
function idx(value) {
  const s = String(value ?? '');
  if (!s) return 0;
  if (!pool.has(s)) pool.set(s, pool.size + 1);
  return pool.get(s);
}

const rows = [];
for (let t = START; t <= END; t += DAY) {
  const dt = new Date(t);
  const y = dt.getUTCFullYear();
  const m = dt.getUTCMonth() + 1;
  const d = dt.getUTCDate();
  const solar = LunarJS.Solar.fromYmd(y, m, d);
  const lunar = solar.getLunar();

  const solarStr = `${y}年${m}月${d}日 星期${WEEK[dt.getUTCDay()]}`;
  const lunarStr = `农历${lunar.getYearInChinese()}年 ${lunar.getMonthInChinese()}月${lunar.getDayInChinese()}`;
  const festivals = [
    ...solar.getFestivals(),
    ...solar.getOtherFestivals(),
    ...lunar.getFestivals(),
    ...lunar.getOtherFestivals(),
  ].filter(Boolean).join('、');
  const jieQi = lunar.getJieQi() || '';
  const pengzu = [lunar.getPengZuGan() || '', lunar.getPengZuZhi() || '']
    .filter(Boolean).join(' ');
  const chongSha = `${lunar.getDayChongDesc() || ''} 煞${lunar.getDaySha() || ''}`;
  const times = lunar.getTimes();

  const rec = [
    idx(solarStr),                       // 0 公历
    idx(lunarStr),                       // 1 农历
    idx(lunar.getYearInGanZhi()),        // 2 年干支
    idx(lunar.getMonthInGanZhi()),       // 3 月干支
    idx(lunar.getDayInGanZhi()),         // 4 日干支
    idx(lunar.getYearShengXiao()),       // 5 生肖
    idx(solar.getXingZuo()),             // 6 星座
    idx(lunar.getDayNaYin()),            // 7 纳音
    idx(pengzu),                         // 8 彭祖百忌
    idx(chongSha),                       // 9 冲煞
    idx(lunar.getDayPositionXiDesc()),   // 10 喜神
    idx(lunar.getDayPositionFuDesc()),   // 11 福神
    idx(lunar.getDayPositionCaiDesc()),  // 12 财神
    idx(lunar.getXiu()),                 // 13 二十八宿
    idx(lunar.getXiuLuck()),             // 14 二十八宿吉凶
    idx(jieQi),                          // 15 节气
    idx(festivals),                      // 16 节日
    idx((lunar.getDayYi() || []).join('、')), // 17 宜
    idx((lunar.getDayJi() || []).join('、')), // 18 忌
    ...times.map((time) => idx(time.getTianShenLuck())), // 19..31 时辰吉凶（13 项，与原版 getTimes 一致）
  ];
  if (rec.length !== FIELDS) throw new Error(`fields mismatch at ${y}-${m}-${d}`);
  rows.push(rec);
}

const strings = [...pool.keys()];
if (strings.length > 65535) throw new Error(`string pool too large: ${strings.length}`);

const pieces = [];
let poolBytes = 0;
for (const s of strings) {
  const b = Buffer.from(s, 'utf8');
  if (b.length > 65535) throw new Error(`string too long: ${s.slice(0, 20)}`);
  const len = Buffer.alloc(2);
  len.writeUInt16LE(b.length, 0);
  pieces.push(len, b);
  poolBytes += 2 + b.length;
}
const poolBuf = Buffer.concat(pieces);

const header = Buffer.alloc(16);
header.write('LALM', 0, 'ascii');          // 0..3 magic
header.writeUInt16LE(1, 4);               // version
header.writeUInt16LE(FIELDS, 6);          // fields per day
header.writeUInt32LE(rows.length, 8);     // days
header.writeUInt32LE(poolBytes, 12);      // string pool bytes

const recBuf = Buffer.alloc(rows.length * FIELDS * 2);
let off = 0;
for (const rec of rows) {
  for (const v of rec) {
    recBuf.writeUInt16LE(v, off);
    off += 2;
  }
}

const out = Buffer.concat([header, poolBuf, recBuf]);
const outPath = process.argv[2] || 'desktop-gpui/assets/almanac_data.bin';
fs.writeFileSync(outPath, out);
console.log('days', rows.length, 'strings', strings.length, 'bytes', out.length, '->', outPath);
