// 从项目已有依赖 lunar-javascript 离线生成 1970–2050 逐日农历/节气/节日数据，供 GPUI Lite 纯 Rust 内嵌。
// 用法：node desktop-gpui/scripts/gen_lunar_data.mjs > desktop-gpui/assets/lunar_data.bin
import fs from 'node:fs';
import { createRequire } from 'node:module';
const require = createRequire(import.meta.url);
const LunarJS = require('lunar-javascript');
const START = Date.UTC(1970, 0, 1);
const END = Date.UTC(2050, 11, 31);
const DAY = 86400000;
const MONTH_CN = ['正','二','三','四','五','六','七','八','九','十','冬','腊'];
const JIEQI = ['小寒','大寒','立春','雨水','惊蛰','春分','清明','谷雨','立夏','小满','芒种','夏至','小暑','大暑','立秋','处暑','白露','秋分','寒露','霜降','立冬','小雪','大雪','冬至'];
const FEST = {'春节':1,'元宵节':2,'清明节':3,'劳动节':4,'端午节':5,'中秋节':6,'重阳节':7,'元旦节':8,'元旦':8,'国庆节':9,'清明':3};
const out = [];
for (let t = START; t <= END; t += DAY) {
  const dt = new Date(t);
  const y = dt.getUTCFullYear(), m = dt.getUTCMonth() + 1, d = dt.getUTCDate();
  const solar = LunarJS.Solar.fromYmd(y, m, d);
  const lunar = solar.getLunar();
  const day = lunar.getDay();
  const lm = Math.abs(lunar.getMonth());
  const leap = lunar.getMonth() < 0 ? 0x80 : 0;
  const jqName = lunar.getJieQi() || '';
  const jq = JIEQI.indexOf(jqName) + 1;
  let fest = 0;
  for (const f of lunar.getFestivals()) if (FEST[f]) fest = FEST[f];
  const h = LunarJS.HolidayUtil.getHoliday(y, m, d);
  if (h && FEST[h.getName()]) fest = FEST[h.getName()];
  if (h && h.isWork() === false && fest === 0) fest = 10;
  out.push(Math.max(1, Math.min(30, day)), Math.max(1, Math.min(12, lm)) | leap, jq & 0xff, fest & 0xff);
}
fs.writeFileSync(process.argv[2] || 'desktop-gpui/assets/lunar_data.bin', Buffer.from(out));
console.log('days', out.length / 4, 'bytes', out.length);
