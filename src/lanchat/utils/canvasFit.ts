/**
 * 远控画面的等比缩放（contain）计算。
 *
 * 为什么必须抽成纯函数并且有测试：这里是「画面被拉伸」的唯一定义点。
 * 历史事故：这里一度被改成 `width = 容器宽, height = 容器高`（把画面硬拉伸铺满），
 * 结果 1920×1080 的对端在 1440×900 的窗口里被横向压扁，
 * 用户做前端开发预览时看到的布局宽度全是错的。
 * 这种错误在代码里看不出来（样式是合法的），只有测试能拦住。
 */

export interface CanvasFitRect {
  /** 画面显示宽度（CSS 像素）。 */
  width: number;
  /** 画面显示高度（CSS 像素）。 */
  height: number;
  /** 显示尺寸 / 对端真实像素。鼠标换算与角落角标都用它。 */
  scale: number;
  /** 画面在容器内的左上角偏移（letterbox 留白的一半）。 */
  left: number;
  top: number;
}

export const EMPTY_FIT_RECT: CanvasFitRect = { width: 0, height: 0, scale: 0, left: 0, top: 0 };

/**
 * 把 frameW×frameH 的画面等比塞进 boxW×boxH 的容器并居中。
 *
 * 取宽高两个方向缩放比里**较小**的那个：取大的会让画面溢出容器被裁掉，
 * 取平均/分别缩放就是「拉伸」——宽高比一旦改变，远端界面在本地看起来就是变形的，
 * 对着它调前端布局会得到完全错误的判断。所以宁可左右（或上下）留黑边。
 *
 * 尺寸一律向下取整（`Math.floor`）而不是四舍五入：多出来的不足一个像素宁可不要，
 * 否则画面可能比容器大 1px，在 `overflow: hidden` 下边缘被切掉一条。
 */
export function fitContain(
  frameW: number,
  frameH: number,
  boxW: number,
  boxH: number,
): CanvasFitRect {
  if (!(frameW > 0) || !(frameH > 0) || !(boxW > 0) || !(boxH > 0)) return EMPTY_FIT_RECT;
  const scale = Math.min(boxW / frameW, boxH / frameH);
  const width = Math.floor(frameW * scale);
  const height = Math.floor(frameH * scale);
  return {
    width,
    height,
    scale,
    left: Math.floor((boxW - width) / 2),
    top: Math.floor((boxH - height) / 2),
  };
}

/**
 * 1:1 原始像素：不缩放，按对端真实像素铺开，容器负责滚动。
 *
 * 单独一个函数是为了让调用点读起来没有分支——两种模式语义完全不同，
 * 混在同一个表达式里最容易写出「既要又不缩放」的东西。
 */
export function fitOneToOne(frameW: number, frameH: number): CanvasFitRect {
  if (!(frameW > 0) || !(frameH > 0)) return EMPTY_FIT_RECT;
  return { width: frameW, height: frameH, scale: 1, left: 0, top: 0 };
}

/**
 * 按显示矩形把本端鼠标坐标换算成对端画面内坐标（不含显示器原点）。
 *
 * `rect` 是 canvas 的 `getBoundingClientRect()`：用真实渲染矩形而不是我们算出来的
 * width/height，是因为浏览器可能因为缩放（devicePixelRatio、页面 zoom）产生偏差，
 * 用实际矩形能让「点到哪就是哪」始终成立。
 *
 * 越界返回 null：引擎会丢弃画面外事件，但早点拦住可以让「停在边缘」的手感更稳。
 */
export function peerPointFromClient(
  clientX: number,
  clientY: number,
  rect: { left: number; top: number; width: number; height: number },
  frameW: number,
  frameH: number,
): { x: number; y: number } | null {
  if (!(frameW > 0) || !(frameH > 0)) return null;
  if (!(rect.width > 0) || !(rect.height > 0)) return null;
  const localX = Math.round(((clientX - rect.left) / rect.width) * frameW);
  const localY = Math.round(((clientY - rect.top) / rect.height) * frameH);
  if (localX < 0 || localY < 0 || localX > frameW || localY > frameH) return null;
  return { x: localX, y: localY };
}
