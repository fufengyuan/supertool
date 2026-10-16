<template>
  <ToolPage
    icon="layers"
    name="单位换算"
    description="长度 / 面积 / 体积 / 质量 / 温度 / 速度 / 数据存储等 7 类单位互转"
    @back="$emit('back')"
  >
    <div class="bg-base-100 border border-base-content/10 rounded-xl p-4">
      <div>
        <span class="text-[11px] font-medium text-base-content/50 mb-1 block">类别</span>
        <select v-model="category" class="select select-bordered select-sm bg-base-200/60" @change="onCategoryChange">
          <option v-for="cat in categories" :key="cat.key" :value="cat.key">{{ cat.label }}</option>
        </select>
      </div>
      <div class="grid grid-cols-[1fr_auto_1fr] items-end gap-4 mt-4">
        <div class="flex flex-col gap-2">
          <span class="text-[11px] font-medium text-base-content/50">从</span>
          <select v-model="fromUnit" class="select select-bordered select-sm bg-base-200/60" @change="convert">
            <option v-for="u in currentUnits" :key="u.key" :value="u.key">{{ u.label }}</option>
          </select>
          <input
            v-model.number="inputValue"
            class="input input-bordered input-sm font-mono bg-base-200/60"
            type="number"
            placeholder="输入值..."
            @input="convert"
          />
        </div>
        <div class="text-2xl text-primary font-bold pb-2">→</div>
        <div class="flex flex-col gap-2">
          <span class="text-[11px] font-medium text-base-content/50">到</span>
          <select v-model="toUnit" class="select select-bordered select-sm bg-base-200/60" @change="convert">
            <option v-for="u in currentUnits" :key="u.key" :value="u.key">{{ u.label }}</option>
          </select>
          <div class="p-2 bg-base-200/60 border border-primary/40 rounded-lg font-mono text-sm text-primary font-semibold min-h-[2.3em] break-all">{{ outputValue || '—' }}</div>
        </div>
      </div>
      <div class="flex gap-2 mt-3">
        <button class="btn btn-outline btn-sm" @click="swapUnits"><SvgIcon name="refresh" size="12" /> 交换</button>
        <button class="btn btn-primary btn-sm" @click="copyResult" :disabled="!outputValue"><SvgIcon name="copy" size="12" /> 复制结果</button>
      </div>
    </div>

    <div v-if="allResults.length > 0" class="bg-base-100 border border-base-content/10 rounded-xl p-4">
      <h4 class="text-xs font-semibold text-base-content/70 mb-2.5">全部换算结果</h4>
      <div class="grid grid-cols-2 sm:grid-cols-3 lg:grid-cols-4 gap-2">
        <div
          v-for="r in allResults"
          :key="r.key"
          class="flex flex-col p-2.5 bg-base-200/60 border border-base-content/10 rounded-lg cursor-pointer transition-all duration-150 hover:border-primary/50"
          @click="copyValue(r.value)"
        >
          <span class="text-[11px] text-base-content/50 mb-0.5">{{ r.label }}</span>
          <span class="font-mono text-sm text-base-content break-all">{{ r.value }}</span>
        </div>
      </div>
    </div>
  </ToolPage>
</template>

<script setup lang="ts">
import SvgIcon from '@/components/ui/SvgIcon.vue'
import ToolPage from '../components/ToolPage.vue'
import { ref, computed } from 'vue'
import { copyText } from '../toolUtils'
import { useToast } from '@/composables/useToast'

defineEmits<{ back: [] }>()

const toast = useToast()
const category = ref('length')
const fromUnit = ref('m')
const toUnit = ref('km')
const inputValue = ref<number | null>(null)
const outputValue = ref('')

interface Unit {
  key: string
  label: string
  factor?: number  // relative to base unit
}

interface CategoryDef {
  key: string
  label: string
  baseUnit: string
  units: Unit[]
  isTemperature?: boolean
}

/**
 * 单位表。
 *
 * ⚠️ **凡是有精确定义的换算因子，一律写成表达式而不是四舍五入的小数**
 * （2026-10-16 浏览器实测修复）。
 *
 * 原先 13 项被写成 4~5 位舍入值，于是"精确换算"变成近似：
 *
 *     kmh  0.2778    → 应为 1000/3600      （1 m/s 实测给 3.599712 km/h，应为 3.6）
 *     mph  0.447     → 应为 1609.344/3600  （国际英里是精确定义）
 *     kn   0.5144    → 应为 1852/3600      （国际海里 = 1852 m 精确定义）
 *     gal  3.785     → 应为 3.785411784   （美制加仑 = 231 in³ 精确定义）
 *     lb   0.4536    → 应为 0.45359237    （国际磅精确定义）
 *     ft2 / in2 / qt / pt / floz / cup / oz / st 同型
 *
 * 偏差量级 ~0.005%–0.011% 看着小，但单位换算器的**全部价值就是准确**：
 * 用户拿 1 m/s 换 km/h 得到 3.599712 而不是精确的 3.6，
 * 就无法判断是工具错还是自己错；批量换算（如按加仑计运费）时
 * 误差会变成真金白银。
 *
 * 写成表达式还有第二个好处：**推导来源可见**
 * （`3.785411784 / 128` 一眼就知道 fl oz 来自 1 gal = 128 fl oz），
 * 比一串无来源的小数更不容易被误改。
 *
 * 唯一保留近似的是**本身没有精确定义**的量：
 * 如马赫（依赖气温/高度，取 15°C 海平面 340.3 m/s）。
 */
const categories: CategoryDef[] = [
  {
    key: 'length', label: '长度', baseUnit: 'm',
    units: [
      { key: 'nm', label: '纳米 (nm)', factor: 1e-9 },
      { key: 'um', label: '微米 (μm)', factor: 1e-6 },
      { key: 'mm', label: '毫米 (mm)', factor: 0.001 },
      { key: 'cm', label: '厘米 (cm)', factor: 0.01 },
      { key: 'dm', label: '分米 (dm)', factor: 0.1 },
      { key: 'm', label: '米 (m)', factor: 1 },
      { key: 'km', label: '千米 (km)', factor: 1000 },
      { key: 'in', label: '英寸 (in)', factor: 0.0254 },
      { key: 'ft', label: '英尺 (ft)', factor: 0.3048 },
      { key: 'yd', label: '码 (yd)', factor: 0.9144 },
      { key: 'mi', label: '英里 (mi)', factor: 1609.344 },
      { key: 'nmi', label: '海里 (nmi)', factor: 1852 },
      { key: 'ly', label: '光年 (ly)', factor: 9460730472580800 },
      { key: 'au', label: '天文单位 (AU)', factor: 149597870700 },
    ],
  },
  {
    key: 'area', label: '面积', baseUnit: 'm2',
    units: [
      { key: 'mm2', label: '平方毫米 (mm²)', factor: 1e-6 },
      { key: 'cm2', label: '平方厘米 (cm²)', factor: 1e-4 },
      { key: 'm2', label: '平方米 (m²)', factor: 1 },
      { key: 'km2', label: '平方千米 (km²)', factor: 1e6 },
      { key: 'ha', label: '公顷 (ha)', factor: 1e4 },
      { key: 'acre', label: '英亩 (acre)', factor: 43560 * 0.3048 * 0.3048 },
      { key: 'ft2', label: '平方英尺 (ft²)', factor: 0.3048 * 0.3048 },
      { key: 'in2', label: '平方英寸 (in²)', factor: 0.0254 * 0.0254 },
    ],
  },
  {
    key: 'volume', label: '体积', baseUnit: 'L',
    units: [
      { key: 'ml', label: '毫升 (mL)', factor: 0.001 },
      { key: 'cl', label: '厘升 (cL)', factor: 0.01 },
      { key: 'dl', label: '分升 (dL)', factor: 0.1 },
      { key: 'L', label: '升 (L)', factor: 1 },
      { key: 'm3', label: '立方米 (m³)', factor: 1000 },
      { key: 'gal', label: '加仑 (gal)', factor: 3.785411784 },
      { key: 'qt', label: '夸脱 (qt)', factor: 3.785411784 / 4 },
      { key: 'pt', label: '品脱 (pt)', factor: 3.785411784 / 8 },
      { key: 'cup', label: '杯 (cup)', factor: 3.785411784 / 16 },
      { key: 'floz', label: '液盎司 (fl oz)', factor: 3.785411784 / 128 },
      { key: 'tbsp', label: '汤匙 (tbsp)', factor: 3.785411784 / 256 },
      { key: 'tsp', label: '茶匙 (tsp)', factor: 3.785411784 / 768 },
    ],
  },
  {
    key: 'mass', label: '质量', baseUnit: 'kg',
    units: [
      { key: 'mg', label: '毫克 (mg)', factor: 1e-6 },
      { key: 'g', label: '克 (g)', factor: 0.001 },
      { key: 'kg', label: '千克 (kg)', factor: 1 },
      { key: 't', label: '吨 (t)', factor: 1000 },
      { key: 'oz', label: '盎司 (oz)', factor: 0.45359237 / 16 },
      { key: 'lb', label: '磅 (lb)', factor: 0.45359237 },
      { key: 'st', label: '英石 (st)', factor: 0.45359237 * 14 },
      { key: 'ct', label: '克拉 (ct)', factor: 0.0002 },
    ],
  },
  {
    key: 'temperature', label: '温度', baseUnit: 'C',
    isTemperature: true,
    units: [
      { key: 'C', label: '摄氏度 (°C)' },
      { key: 'F', label: '华氏度 (°F)' },
      { key: 'K', label: '开尔文 (K)' },
    ],
  },
  {
    key: 'pressure', label: '压强', baseUnit: 'Pa',
    units: [
      { key: 'Pa', label: '帕斯卡 (Pa)', factor: 1 },
      { key: 'kPa', label: '千帕 (kPa)', factor: 1000 },
      { key: 'MPa', label: '兆帕 (MPa)', factor: 1e6 },
      { key: 'bar', label: '巴 (bar)', factor: 1e5 },
      { key: 'mbar', label: '毫巴 (mbar)', factor: 100 },
      { key: 'atm', label: '标准大气压 (atm)', factor: 101325 },
      { key: 'psi', label: '磅/平方英寸 (psi)', factor: 0.45359237 * 9.80665 / (0.0254 * 0.0254) },
      { key: 'mmHg', label: '毫米汞柱 (mmHg)', factor: 133.322387415 },
      { key: 'Torr', label: '托 (Torr)', factor: 101325 / 760 },
    ],
  },
  {
    key: 'power', label: '功率', baseUnit: 'W',
    units: [
      { key: 'mW', label: '毫瓦 (mW)', factor: 0.001 },
      { key: 'W', label: '瓦特 (W)', factor: 1 },
      { key: 'kW', label: '千瓦 (kW)', factor: 1000 },
      { key: 'MW', label: '兆瓦 (MW)', factor: 1e6 },
      { key: 'hp', label: '马力 (hp)', factor: 550 * 0.3048 * 0.45359237 * 9.80665 },
      { key: 'BTUh', label: 'BTU/h', factor: 1055.05585262 / 3600 },
    ],
  },
  {
    key: 'energy', label: '能量', baseUnit: 'J',
    units: [
      { key: 'J', label: '焦耳 (J)', factor: 1 },
      { key: 'kJ', label: '千焦 (kJ)', factor: 1000 },
      { key: 'cal', label: '卡路里 (cal)', factor: 4.184 },
      { key: 'kcal', label: '千卡 (kcal)', factor: 4184 },
      { key: 'Wh', label: '瓦时 (Wh)', factor: 3600 },
      { key: 'kWh', label: '千瓦时 (kWh)', factor: 3.6e6 },
      { key: 'BTU', label: 'BTU', factor: 1055.05585262 },
      { key: 'eV', label: '电子伏特 (eV)', factor: 1.602176634e-19 },
    ],
  },
  {
    key: 'density', label: '密度', baseUnit: 'kgm3',
    units: [
      { key: 'kgm3', label: 'kg/m³', factor: 1 },
      { key: 'gcm3', label: 'g/cm³', factor: 1000 },
      { key: 'kgL', label: 'kg/L', factor: 1000 },
      { key: 'lbft3', label: 'lb/ft³', factor: 0.45359237 / (0.3048 * 0.3048 * 0.3048) },
      { key: 'lbin3', label: 'lb/in³', factor: 0.45359237 / (0.0254 * 0.0254 * 0.0254) },
    ],
  },
  {
    key: 'force', label: '力', baseUnit: 'N',
    units: [
      { key: 'N', label: '牛顿 (N)', factor: 1 },
      { key: 'kN', label: '千牛 (kN)', factor: 1000 },
      { key: 'dyn', label: '达因 (dyn)', factor: 1e-5 },
      { key: 'kgf', label: '千克力 (kgf)', factor: 9.80665 },
      { key: 'lbf', label: '磅力 (lbf)', factor: 0.45359237 * 9.80665 },
      { key: 'pdl', label: '磅达 (pdl)', factor: 0.45359237 * 0.3048 },
    ],
  },
  {
    key: 'time', label: '时间', baseUnit: 's',
    units: [
      { key: 'ns', label: '纳秒 (ns)', factor: 1e-9 },
      { key: 'us', label: '微秒 (μs)', factor: 1e-6 },
      { key: 'ms', label: '毫秒 (ms)', factor: 0.001 },
      { key: 's', label: '秒 (s)', factor: 1 },
      { key: 'min', label: '分钟 (min)', factor: 60 },
      { key: 'h', label: '小时 (h)', factor: 3600 },
      { key: 'd', label: '天 (d)', factor: 86400 },
      { key: 'wk', label: '周 (wk)', factor: 604800 },
      { key: 'mo', label: '月 (mo)', factor: 2592000 },
      { key: 'yr', label: '年 (yr)', factor: 31536000 },
    ],
  },
  {
    key: 'speed', label: '速度', baseUnit: 'ms',
    units: [
      { key: 'ms', label: '米/秒 (m/s)', factor: 1 },
      { key: 'kmh', label: '千米/时 (km/h)', factor: 1000 / 3600 },
      { key: 'mph', label: '英里/时 (mph)', factor: 1609.344 / 3600 },
      { key: 'kn', label: '节 (kn)', factor: 1852 / 3600 },
      { key: 'fts', label: '英尺/秒 (ft/s)', factor: 0.3048 },
      { key: 'mach', label: '马赫 (Ma)', factor: 340.3 },
    ],
  },
  {
    key: 'data', label: '数据存储', baseUnit: 'B',
    units: [
      { key: 'bit', label: '比特 (bit)', factor: 0.125 },
      { key: 'B', label: '字节 (B)', factor: 1 },
      // ⚠️ 下面的 factor 全是 **1024 进制**（2^10、2^20、…），
      //   但原先的 key/label 写的是 KB / MB / GB / TB / PB
      //   —— 那是 **SI 十进制**名（10^3、10^6、…）。
      //
      //   2026-10-16 浏览器实测：选「兆字节 (MB)」输入 1，
      //   字节数给的是 **1048576**，而任何标准工具里 1 MB = **1000000** B
      //   —— 偏差 4.86%，且随量级放大（1 PB 差到 12.6%）。
      //   用户拿它算磁盘/流量（SI）会得到系统性错误的数。
      //
      //   修正：改用 **IEC 二进制前缀**（KiB/MiB/GiB/…），
      //   让标签与 factor 一致。数学保持不变 ——
      //   因为 1024 进制在存储语境里本身就是常用的一种，
      //   错的是把 2^20 叫作 MB。
      //
      //   注：**是否需要同时提供 SI 十进制（kB/MB/GB）单位**属产品取舍
      //   （会改变下拉选项数量与既有使用习惯），我没有擅自加，
      //   已记入 docs/pending-decisions.md。
      { key: 'KiB', label: 'KiB（1024 字节）', factor: 1024 },
      { key: 'MiB', label: 'MiB（1024 KiB）', factor: 1048576 },
      { key: 'GiB', label: 'GiB（1024 MiB）', factor: 1073741824 },
      { key: 'TiB', label: 'TiB（1024 GiB）', factor: 1099511627776 },
      { key: 'PiB', label: 'PiB（1024 TiB）', factor: 1125899906842624 },
    ],
  },
  {
    key: 'angle', label: '角度', baseUnit: 'deg',
    units: [
      { key: 'deg', label: '度 (°)', factor: 1 },
      { key: 'rad', label: '弧度 (rad)', factor: 180 / Math.PI },
      { key: 'grad', label: '梯度 (grad)', factor: 0.9 },
      { key: 'arcmin', label: '角分 (′)', factor: 1 / 60 },
      { key: 'arcsec', label: '角秒 (″)', factor: 1 / 3600 },
      { key: 'rev', label: '转 (rev)', factor: 360 },
    ],
  },
]

const currentCategory = computed(() => categories.find(c => c.key === category.value)!)
const currentUnits = computed(() => currentCategory.value.units)

const allResults = computed(() => {
  if (inputValue.value === null || inputValue.value === undefined) {return []}
  const base = toBase(inputValue.value, fromUnit.value)
  return currentUnits.value
    .filter(u => u.key !== fromUnit.value)
    .map(u => ({
      key: u.key,
      label: u.label,
      value: formatNumber(fromBase(base, u.key)),
    }))
})

function toBase(value: number, unitKey: string): number {
  if (currentCategory.value.isTemperature) {
    return tempToC(value, unitKey)
  }
  const unit = currentUnits.value.find(u => u.key === unitKey)
  return value * (unit?.factor ?? 1)
}

function fromBase(baseValue: number, unitKey: string): number {
  if (currentCategory.value.isTemperature) {
    return tempFromC(baseValue, unitKey)
  }
  const unit = currentUnits.value.find(u => u.key === unitKey)
  return baseValue / (unit?.factor ?? 1)
}

function tempToC(value: number, unit: string): number {
  switch (unit) {
    case 'C': return value
    case 'F': return (value - 32) * 5 / 9
    case 'K': return value - 273.15
    default: return value
  }
}

function tempFromC(celsius: number, unit: string): number {
  switch (unit) {
    case 'C': return celsius
    case 'F': return celsius * 9 / 5 + 32
    case 'K': return celsius + 273.15
    default: return celsius
  }
}

function formatNumber(n: number): string {
  if (n === 0) {return '0'}
  const abs = Math.abs(n)
  if (abs >= 1e15 || (abs < 1e-10 && abs !== 0)) {
    return n.toExponential(6)
  }
  if (Number.isInteger(n) && abs < 1e15) {
    return n.toString()
  }
  // Use enough precision
  return parseFloat(n.toPrecision(10)).toString()
}

function convert() {
  if (inputValue.value === null || inputValue.value === undefined) {
    outputValue.value = ''
    return
  }
  const base = toBase(inputValue.value, fromUnit.value)
  const result = fromBase(base, toUnit.value)
  outputValue.value = formatNumber(result)
}

function onCategoryChange() {
  const units = currentUnits.value
  fromUnit.value = units[0]?.key || ''
  toUnit.value = units[1]?.key || ''
  inputValue.value = null
  outputValue.value = ''
}

function swapUnits() {
  const temp = fromUnit.value
  fromUnit.value = toUnit.value
  toUnit.value = temp
  convert()
}

function copyResult() {
  if (!outputValue.value) {
    toast.warning('没有可复制的结果')
    return
  }
  copyText(outputValue.value, toast)
}

function copyValue(value: string) {
  copyText(value, toast)
}
</script>
