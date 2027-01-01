// 离线导出汉字转拼音数据（字符默认读音 + 词组多音校正），来源项目内 pinyin-pro。
// 输出 assets/pinyin_data.tsv：
//   c\t<汉字>\t<带声调拼音>
//   p\t<词组>\t<空格分隔的带声调拼音>
import fs from 'node:fs';
import path from 'node:path';
import { createRequire } from 'node:module';
const require = createRequire(import.meta.url);
const { pinyin } = require('pinyin-pro');

const src = fs.readFileSync(path.resolve('node_modules/pinyin-pro/dist/index.js'), 'utf8');
const start = src.indexOf('C={') + 2;
let i = start, depth = 0, inStr = false, esc = false;
for (; i < src.length; i++) {
  const c = src[i];
  if (inStr) {
    if (esc) esc = false;
    else if (c === '\\') esc = true;
    else if (c === '"') inStr = false;
    continue;
  }
  if (c === '"') { inStr = true; continue; }
  if (c === '{') depth++;
  else if (c === '}') { depth--; if (depth === 0) { i++; break; } }
}
const phraseDict = JSON.parse(src.slice(start, i));

const lines = [];
// 常用 CJK 基本区：U+4E00..U+9FFF（20992 字）
for (let cp = 0x4e00; cp <= 0x9fff; cp++) {
  const ch = String.fromCodePoint(cp);
  const py = pinyin(ch, { toneType: 'symbol', type: 'array' })[0];
  if (py && py !== ch) lines.push(`c\t${ch}\t${py}`);
}
const defaultOf = (ch) => {
  const py = pinyin(ch, { toneType: 'symbol', type: 'array' })[0];
  return py || ch;
};
// 仅保留与逐字默认读音不同的词组，减少运行时数据量
for (const [word, py] of Object.entries(phraseDict)) {
  if (word.length !== 2 && word.length !== 3 && word.length !== 4) continue;
  const perChar = Array.from(word).map(defaultOf).join(' ');
  if (perChar !== py) lines.push(`p\t${word}\t${py}`);
}
const out = path.resolve('desktop-gpui/assets/pinyin_data.tsv');
fs.mkdirSync(path.dirname(out), { recursive: true });
fs.writeFileSync(out, lines.join('\n') + '\n', 'utf8');
console.log(`pinyin data: ${lines.length} lines, ${fs.statSync(out).size} bytes -> ${out}`);
