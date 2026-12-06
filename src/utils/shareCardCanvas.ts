/**
 * 要闻速览图的 Canvas 绘制
 *
 * # 为什么不用 DOM + html-to-image
 * 预览与导出必须是**同一份实现**。DOM 预览 + 截图导出会出现两种漂移：
 * 字体在截图时没加载完、`backdrop-filter` 之类的效果合成失败、行高在不同
 * 设备上算法不同。Canvas 画一遍、预览直接显示这张画布、导出直接取 dataURL，
 * 三者天然一致。
 *
 * # 版式：日报体例
 * 标题（主线）→ 导语（一句结论）→ 要点（重点 / 关注 / 留意）→ 国内市场
 * （一句方向判断 + 带数字的事实）→ 主题（主题名 + 段落 + 带数字的事实）。
 * 与阅读区里的日报同构，读到哪一段都认得。
 * 图上**不出现来源**：媒体名、"据 XX 报道"、引用编号一概没有——这是一份
 * 成品文字，不是一份索引。
 *
 * # 尺寸：定宽长图（1080 × 内容高度，最短 720）
 * 宽度固定 1080，高度由内容算出来：要点多、主题长，图就往下长。此前是固定
 * 1080×1440，装不下时只能压行距——压到 1.15 时两行正文几乎贴在一起，而
 * 「哪一家、卖给谁」这些细节正是这种压缩下最先看不清的部分。
 * 图在微信里本来就是点开才看全，长度不构成负担。
 *
 * # 排版：页眉与字号写死，正文一路往下流
 * 页眉（品牌 / 日期 / 分隔线）位置固定，各级字号固定，正文按
 * 标题 → 导语 → 要点 → 主题 → 事实 顺序、`y += 行数 × 行高` 往下排，
 * 页脚贴在内容末尾。**不设行数上限，也不设总高上限**——能排多少排多少，
 * 排不下是模型写太长的问题，不该由排版器替它删句子。
 */

/** 画布宽度（固定） */
export const CARD_W = 1080
/**
 * 最短高度
 *
 * 只防「一张 1080×500 的横幅」这种极端情况，不再用来凑 3:4：正常一天
 * 三到五条要点、两三个主题，自然落在 1500–2000；清淡的日子就该是一张短一点的图。
 */
export const CARD_MIN_H = 720

export interface ShareCardHighlight {
  /** high / medium / low */
  level: string
  text: string
}

export interface ShareCardTopic {
  name: string
  summary: string
  facts: string[]
}

/**
 * 国内市场关注点
 *
 * 与主题不同：主题是「哪几件事」，这块是「国内昨天怎么走」——一句方向判断
 * 加两三条带数字的事实。它单独成块，是因为海外大事会占满要点与主题的配额。
 */
export interface ShareCardDomestic {
  headline: string
  facts: string[]
}

export interface ShareCardStats {
  articles: number
  feeds: number
  topics: number
}

/** 与 Rust `sharecard::ShareCard` 对齐（camelCase） */
export interface ShareCard {
  date: string
  weekday: string
  /** 覆盖区间（12-01 全天）。图上不画，只供应用内的说明行与降级标题使用 */
  coverage: string
  title: string
  lead: string
  highlights: ShareCardHighlight[]
  /** 国内市场块；模型判断素材撑不起一段主线时可能不存在（旧存档也没有） */
  domestic?: ShareCardDomestic | null
  topics: ShareCardTopic[]
  stats: ShareCardStats
  aiUsed: boolean
  fallbackReason: string
  /** 因数字在素材里找不到出处而被整条丢弃的要点 / 事实条数（旧存档缺省 0）
   *  图上不画这个数（图是截图转发的），只在弹窗里说明"丢了几条" */
  droppedNumbers?: number
}

/**
 * 图上署名行的标语
 *
 * 选它的两条依据：① 图本身画的就是这条链路的产物（昨天的信息流 → 今天的几条），
 * 标语与内容说的是同一件事，不是外加的装饰；② 八个字（含标点）在 21px 下约
 * 210px，字标之后、日期之前刚好放得下，换成十几字会顶到右上角的日期。
 *
 * 每次绘制的都是同一句：品牌语一旦按内容变化，就不再是品牌语。
 */
const SLOGAN = '从信息流，到判断'

/**
 * 国内市场块的眉标
 *
 * 写「国内市场」而不是「A 股」：这张图会在朋友圈被非专业读者看到，
 * 后者要先知道 A 股是什么。
 */
const DOMESTIC_LABEL = '国内市场'

/** 配色：与报告/应用同一套中性阶，主色只做强调，不铺面 */
const C = {
  paper: '#fbfaf7',
  ink: '#16181d',
  ink2: '#505560',
  ink3: '#8b909c',
  hair: '#dcd9d1',
  accent: '#2563eb',
}

const FONT = "'Noto Sans SC Variable','Noto Sans SC','PingFang SC','Noto Sans CJK SC','Microsoft YaHei',sans-serif"

/** 版心 */
const PAD = 72
const RIGHT = CARD_W - PAD
const CONTENT_W = RIGHT - PAD

/**
 * 版式度量
 *
 * 字号与行高都是死值，不随内容多少让步——这是「固定字格式、按文章往下排」
 * 的前提。标题 48 / 62 是图上最重的一行；要点 27 / 46 是「连续读三段话」的
 * 松弛度，这是发到手机上看、再点开放大的图，字不能按印刷品的密度排。
 */
const M = {
  /** 页眉品牌基线（字标那行） */
  brandY: 82,
  /** 页眉标语基线
      字标下方 36px：再近会读成同一个词组，再远就和下方分隔线抢空间。 */
  sloganY: 118,
  sloganSize: 21,
  /** 页眉分隔线（标语下 44px） */
  dividerY: 162,
  /** 标题首行基线
      基线在分隔线下 100px（48px 标题的视觉空隙约 65px）：这段白是「署名区 /
      正文区」的分界，比页眉内部的 44px 更宽；再近标题就压到分隔线上，
      读起来像页眉的一部分。
      页眉里不再画「覆盖区间」（那天的日期由右上角日期与标题本身交代），
      所以这里的起点比留着一行小字时更靠上。 */
  titleY: 262,
  titleSize: 48,
  titleLh: 62,
  /** 标题末行 → 导语首行 */
  leadGap: 26,
  leadSize: 27,
  leadLh: 46,
  /** 导语左侧竖线宽与内缩 */
  leadBarW: 3,
  leadIndent: 22,
  /** 导语 / 上一条要点 → 本条要点 */
  hlGap: 40,
  hlSize: 27,
  hlLh: 46,
  /** 要点标签字号、与正文的间距 */
  hlLabelSize: 20,
  hlLabelGap: 18,
  /** 上一条要点 → 国内市场标签
      与 ruleGap 相当：这是一个换节的位置，隔断要比条目间距（40）明显更大，
      否则读者会把它当成又一条要点。 */
  domesticGap: 54,
  domesticLabelSize: 20,
  /** 标签 → 主线首行
      42 比「标签字号 + 行高」略紧：标签是这块的眉标，不该和判断句平起平坐。 */
  domesticLabelToHeadline: 42,
  /** 主线：比主题段落（26/400）重一档，因为它是判断而不是叙述 */
  domesticHeadlineSize: 27,
  domesticHeadlineLh: 46,
  /** 主线 → 首条事实 */
  domesticHeadlineToFacts: 22,
  /** 要点块 → 主题分隔线 */
  ruleGap: 54,
  /** 分隔线 → 第一个主题名基线 */
  ruleToTopic: 48,
  topicNameSize: 32,
  topicNameLh: 38,
  /** 主题名 → 段落首行
      46 时实测基线间隔 46、视觉空隙只剩约 15px：32px 的标题压着 26px 的正文，
      标题看起来不像在管这一段。给到 54，视觉空隙回到 23px 左右。 */
  topicNameToSummary: 54,
  topicSize: 26,
  topicLh: 44,
  /** 段落 → 事实 */
  summaryToFacts: 20,
  factSize: 24,
  factLh: 40,
  /** 事实项目符号的位置与正文起点（符号圆心 / 文字左边界） */
  factDotX: 7,
  factIndent: 26,
  /** 事实之间 */
  factGap: 12,
  /** 主题之间
      66 > topicNameToSummary(54)：隔断要比「标题到正文」的间隔更大，
      否则主题名读起来像是上一段的尾巴，而不是自己这一节的开头。 */
  topicGap: 66,
}

/** 最后一个区块底部到页脚分隔线的最小距离 */
const FOOTER_GAP = 44
/** 页脚块高度（分隔线以下：正文基线 +44，底部再留一段白） */
const FOOTER_BLOCK = 92

/** 要点等级 → 图上显示的标签与颜色 */
const LEVELS: Record<string, { label: string; color: string }> = {
  high: { label: '重点', color: C.accent },
  medium: { label: '关注', color: C.ink2 },
  low: { label: '留意', color: C.ink3 },
}

/**
 * 带字距的文本绘制
 *
 * Canvas 的 `letterSpacing` 在 WebView 里支持不一致，这里逐字定位保证一致。
 * 只用于小字号的全大写/标签类文本（字距是它们的设计语言）。
 */
function drawTracked(
  ctx: CanvasRenderingContext2D,
  text: string,
  x: number,
  y: number,
  spacing: number,
): void {
  let cx = x
  for (const ch of text) {
    ctx.fillText(ch, cx, y)
    cx += ctx.measureText(ch).width + spacing
  }
}

/**
 * 不能出现在行首的字符
 *
 * 中文排版的基本规则（避头点）。不做这一步，一句「…占比提升至 38%」会把句号
 * 挤到下一行单独成行——图发出去就是排版事故，而且一眼就能看出来。
 */
const NO_LINE_START = '。，、；：！？）〕》」』”’…%％·'

/**
 * ASCII 记号（数字、单位缩写）在行尾时的匹配
 *
 * 「12 英寸」「28nm」「38%」这类记号的宽度远小于一个汉字，按字断行时很容易
 * 从中间劈开——图上会出现上一行结尾「两条 1」、下一行开头「2 英寸产线」。
 * 折行时若下一字符仍是 ASCII 且当前行以 ASCII 结尾，就退到记号起点再断。
 */
const ASCII_TAIL = /[A-Za-z0-9%][A-Za-z0-9%.+\-/]*$/
const ASCII_NEXT = /[A-Za-z0-9%]/

/**
 * 折行（首行可缩进，不限行数）
 *
 * 首行缩进有两个用途：要点让出左侧标签的宽度、事实让出项目符号的位置。
 * 缩进只作用于首行，后续行回到左边界——这样读起来是「正文从这里开始」，
 * 而不是整块文字被推到一个奇怪的位置。
 *
 * # 为什么不设行数上限
 * 图是定宽长图，高度由内容算出来，多一行就往下长一行。上限的唯一实际效果是
 * 把写到一半的句子砍掉再补一个省略号——那是在替作者改稿。曾经有上限，是为了
 * 塞进 1080×1440 的定高版面；定高取消后，它只剩坏处。
 */
function wrapWithIndent(
  ctx: CanvasRenderingContext2D,
  text: string,
  firstIndent: number,
  maxWidth: number,
): string[] {
  const chars = Array.from(text)
  const out: string[] = []
  let line = ''
  let avail = Math.max(80, maxWidth - firstIndent)

  for (let i = 0; i < chars.length; i++) {
    const ch = chars[i]
    if (!line || ctx.measureText(line + ch).width <= avail) {
      line += ch
      continue
    }

    // 标点跟着上一行走：宁可这一行超出一两个字宽，也不让句号独占一行
    if (NO_LINE_START.includes(ch)) {
      line += ch
      continue
    }

    // 别把数字/单位从中间劈开：退到记号起点，把整个记号带到下一行。
    // 记号本身比一行还宽时（cut === 0）只能按字断，否则会死循环。
    let cut = line.length
    if (ASCII_NEXT.test(ch)) {
      const tail = ASCII_TAIL.exec(line)
      if (tail) cut = line.length - tail[0].length
    }

    if (cut > 0) {
      out.push(line.slice(0, cut))
      line = line.slice(cut) + ch
      avail = maxWidth
      continue
    }

    out.push(line)
    line = ch
    avail = maxWidth
  }
  /**
   * 避免孤字
   *
   * 折行结束后末行只剩一两个字（「…同时开 / 打」）在中文排版里算显眼的毛病：
   * 一行一字的尾巴会把前一行读断，标题尤其难看。处理方式是从上一行末尾借
   * 一两个字下来——上一行本来就是满的，少两个字仍成立；末行本来就短，多两个字
   * 也不会超宽（借之前先量一次，超宽就保持原样）。
   */
  const rebalance = (lines: string[], minChars = 3): string[] => {
    if (lines.length < 2) return lines
    const last = Array.from(lines[lines.length - 1])
    if (last.length >= minChars) return lines
    const prev = Array.from(lines[lines.length - 2])
    const need = minChars - last.length
    if (prev.length <= need) return lines
    const moved = prev.slice(prev.length - need).join('')
    const candidate = moved + last.join('')
    if (ctx.measureText(candidate).width > maxWidth) return lines
    lines[lines.length - 2] = prev.slice(0, prev.length - need).join('')
    lines[lines.length - 1] = candidate
    return lines
  }

  if (line) out.push(line)
  return rebalance(out)
}

/**
 * 填充圆角矩形（带退路）
 *
 * `ctx.roundRect` 是较新的 API（Safari 16.4 / WebKitGTK 2.40 才有）。旧 WebView
 * 上直接调用会抛 `roundRect is not a function`，一次小色块画不出来会把整张图
 * 带进错误提示——少两个圆角远好过没有图。
 */
function fillRoundRect(
  ctx: CanvasRenderingContext2D,
  x: number,
  y: number,
  w: number,
  h: number,
  r: number,
): void {
  if (typeof ctx.roundRect === 'function') {
    ctx.beginPath()
    ctx.roundRect(x, y, w, h, r)
    ctx.fill()
    return
  }
  ctx.fillRect(x, y, w, h)
}

/**
 * 一个绘制单元
 *
 * 排版阶段只产出「在哪个基线画什么」，绘制阶段照着执行。两遍共用同一份坐标：
 * 早先的写法是量高度、算偏移各写一遍，改一处忘另一处就会出现「标题压在段落上」
 * 这种只有肉眼能发现的问题。
 */
type Op =
  | { kind: 'title'; y: number; lines: string[] }
  | { kind: 'lead'; y: number; lines: string[] }
  | {
      kind: 'highlight'
      y: number
      label: string
      color: string
      indent: number
      lines: string[]
    }
  | { kind: 'rule'; y: number }
  | { kind: 'domesticLabel'; y: number }
  | { kind: 'domesticHeadline'; y: number; lines: string[] }
  | { kind: 'topicName'; y: number; text: string }
  | { kind: 'summary'; y: number; lines: string[] }
  | { kind: 'fact'; y: number; lines: string[] }

/**
 * 把要闻速览图画到画布上
 *
 * 两遍：先排（折行 + 记录基线）定画布尺寸，再照着 op 列表画。分两遍是因为
 * 「定宽长图」的高度由内容决定，而 `canvas` 的尺寸一旦设置就会清空内容——
 * 边量边画会把已经画好的页眉冲掉。
 *
 * @param canvas - 目标画布（会被重置为 1080 × 内容高度，最短 720）
 * @param card - 后端返回的结构化数据
 */
export async function drawShareCard(canvas: HTMLCanvasElement, card: ShareCard): Promise<void> {
  // 临时高度：折行只依赖字体度量，与画布尺寸无关；等排完再定最终高度
  canvas.width = CARD_W
  canvas.height = CARD_MIN_H
  const ctx = canvas.getContext('2d')
  if (!ctx) return

  // 字体加载完再画：WebView 里首帧绘制常常发生在中文字体就绪之前，
  // 那一下会画成系统兜底字体，导出后才发现字形不对
  if (document.fonts?.ready) await document.fonts.ready

  ctx.textBaseline = 'alphabetic'

  // ── 1. 排版：决定画布高度的同时把每个块的基线定下来 ──
  const ops: Op[] = []
  let y = M.titleY

  if (card.title) {
    ctx.font = `700 ${M.titleSize}px ${FONT}`
    const lines = wrapWithIndent(ctx, card.title, 0, CONTENT_W)
    ops.push({ kind: 'title', y, lines })
    y += lines.length * M.titleLh
  }

  if (card.lead) {
    y += M.leadGap
    ctx.font = `400 ${M.leadSize}px ${FONT}`
    const lines = wrapWithIndent(ctx, card.lead, 0, CONTENT_W - M.leadIndent)
    ops.push({ kind: 'lead', y, lines })
    y += lines.length * M.leadLh
  }

  for (const h of card.highlights) {
    const level = LEVELS[h.level] ?? LEVELS.medium
    y += M.hlGap
    // 标签宽度决定首行缩进：标签和正文排在同一行，读起来是「重点：……」的句式
    ctx.font = `600 ${M.hlLabelSize}px ${FONT}`
    const labelW = ctx.measureText(level.label).width + M.hlLabelGap
    ctx.font = `400 ${M.hlSize}px ${FONT}`
    const lines = wrapWithIndent(ctx, h.text, labelW, CONTENT_W)
    ops.push({ kind: 'highlight', y, label: level.label, color: level.color, indent: labelW, lines })
    y += lines.length * M.hlLh
  }

  // ── 国内市场：独立一块，排在要点之后、主题之前 ──
  //
  // 位置的理由是阅读顺序：上面是「全球发生了什么」，下面是「几件值得展开的事」，
  // 中间这一块回答「对国内意味着什么」。放进主题里会被淹没，放到最末又会被
  // 页脚截断阅读节奏。
  const domestic = card.domestic
  if (domestic && domestic.headline && domestic.facts.length) {
    y += M.domesticGap
    ops.push({ kind: 'domesticLabel', y })
    y += M.domesticLabelToHeadline

    ctx.font = `600 ${M.domesticHeadlineSize}px ${FONT}`
    const lines = wrapWithIndent(ctx, domestic.headline, 0, CONTENT_W)
    ops.push({ kind: 'domesticHeadline', y, lines })
    y += lines.length * M.domesticHeadlineLh

    domestic.facts.forEach((fact, i) => {
      y += i === 0 ? M.domesticHeadlineToFacts : M.factGap
      ctx.font = `400 ${M.factSize}px ${FONT}`
      const flines = wrapWithIndent(ctx, fact, 0, CONTENT_W - M.factIndent)
      ops.push({ kind: 'fact', y, lines: flines })
      y += flines.length * M.factLh
    })
  }

  if (card.topics.length) {
    y += M.ruleGap
    ops.push({ kind: 'rule', y })
    y += M.ruleToTopic

    card.topics.forEach((t, i) => {
      if (i > 0) y += M.topicGap
      ops.push({ kind: 'topicName', y, text: t.name })
      y += M.topicNameToSummary

      if (t.summary) {
        ctx.font = `400 ${M.topicSize}px ${FONT}`
        const lines = wrapWithIndent(ctx, t.summary, 0, CONTENT_W)
        ops.push({ kind: 'summary', y, lines })
        y += lines.length * M.topicLh
      }

      t.facts.forEach((fact, j) => {
        if (j === 0) y += M.summaryToFacts
        else y += M.factGap
        ctx.font = `400 ${M.factSize}px ${FONT}`
        // firstIndent 传 0：事实的每一行都画在 PAD+factIndent，缩进是整个块的
        // 左边界，不是「首行多缩一点」。此前把 factIndent 传成 firstIndent，
        // 又被函数在内层减了一次 → 首行可用宽度少了 26px，句子提前折行。
        const lines = wrapWithIndent(ctx, fact, 0, CONTENT_W - M.factIndent)
        ops.push({ kind: 'fact', y, lines })
        y += lines.length * M.factLh
      })
    })
  }

  // ── 2. 定尺寸，再照着 op 列表整块画 ──
  const height = Math.max(CARD_MIN_H, y + FOOTER_GAP + FOOTER_BLOCK)
  const footerY = height - FOOTER_BLOCK

  canvas.width = CARD_W
  canvas.height = height
  ctx.clearRect(0, 0, CARD_W, height)
  ctx.fillStyle = C.paper
  ctx.fillRect(0, 0, CARD_W, height)
  ctx.textBaseline = 'alphabetic'
  ctx.textAlign = 'left'

  // ── 页眉：字标 + 标语 + 日期 ──
  ctx.fillStyle = C.accent
  fillRoundRect(ctx, PAD, 62, 26, 26, 7)
  ctx.strokeStyle = '#ffffff'
  ctx.lineWidth = 2
  ctx.lineCap = 'round'
  ctx.beginPath()
  ctx.moveTo(PAD + 7, 71)
  ctx.lineTo(PAD + 19, 71)
  ctx.moveTo(PAD + 7, 76)
  ctx.lineTo(PAD + 16, 76)
  ctx.moveTo(PAD + 7, 81)
  ctx.lineTo(PAD + 13, 81)
  ctx.stroke()

  // 字标用 ink2 而不是 ink3：页眉是这张图的署名，得比标语实一点。
  // 两者同色时（都 ink3）只有字号差 1px，读起来是一行字被拆成两块。
  ctx.fillStyle = C.ink2
  ctx.textAlign = 'left'
  ctx.font = `500 22px ${FONT}`
  drawTracked(ctx, 'READFLOW · 要闻速览', PAD + 42, M.brandY, 1.2)

  // 标语：字标之下、分隔线之上，与图标左缘同级（页边）。
  // 从 PAD+42 起排会吊在字标正下方，看起来像字标的第二行；从 PAD 起排，
  // 「图标 + 字标」才是一个整体，标语是它的注解。
  // 不做右对齐——右边留给日期，两条右对齐的短文本会互相打断。
  ctx.fillStyle = C.ink3
  ctx.font = `400 ${M.sloganSize}px ${FONT}`
  drawTracked(ctx, SLOGAN, PAD, M.sloganY, 1)

  ctx.textAlign = 'right'
  ctx.fillStyle = C.ink3
  ctx.font = `400 22px ${FONT}`
  ctx.fillText(`${card.date} ${card.weekday}`, RIGHT, M.brandY)

  // ── 分隔线 ──
  ctx.strokeStyle = C.hair
  ctx.lineWidth = 1
  ctx.beginPath()
  ctx.moveTo(PAD, M.dividerY)
  ctx.lineTo(RIGHT, M.dividerY)
  ctx.stroke()

  // ── 按 op 列表绘制 ──
  for (const op of ops) {
    switch (op.kind) {
      case 'title': {
        ctx.textAlign = 'left'
        ctx.fillStyle = C.ink
        ctx.font = `700 ${M.titleSize}px ${FONT}`
        op.lines.forEach((line, i) => ctx.fillText(line, PAD, op.y + i * M.titleLh))
        break
      }

      case 'lead': {
        // 左侧竖线把「结论」从正文里摘出来：它是这张图的立场，不是素材
        const lastBaseline = op.y + (op.lines.length - 1) * M.leadLh
        ctx.fillStyle = C.accent
        ctx.fillRect(PAD, op.y - M.leadSize - 4, M.leadBarW, lastBaseline - op.y + M.leadSize + 18)
        ctx.fillStyle = C.ink2
        ctx.font = `400 ${M.leadSize}px ${FONT}`
        op.lines.forEach((line, i) =>
          ctx.fillText(line, PAD + M.leadIndent, op.y + i * M.leadLh),
        )
        break
      }

      case 'highlight': {
        ctx.textAlign = 'left'
        ctx.fillStyle = op.color
        ctx.font = `600 ${M.hlLabelSize}px ${FONT}`
        drawTracked(ctx, op.label, PAD, op.y, 1.5)
        ctx.fillStyle = C.ink
        ctx.font = `400 ${M.hlSize}px ${FONT}`
        op.lines.forEach((line, i) =>
          ctx.fillText(line, PAD + (i === 0 ? op.indent : 0), op.y + i * M.hlLh),
        )
        break
      }

      case 'domesticLabel': {
        // 眉标 + 一条拉到右缘的细线：这块读起来是「一节」，与主题名的竖条标记
        // 是两种不同的分节方式，不会互相混淆。
        ctx.textAlign = 'left'
        ctx.fillStyle = C.accent
        ctx.font = `600 ${M.domesticLabelSize}px ${FONT}`
        drawTracked(ctx, DOMESTIC_LABEL, PAD, op.y, 2)
        ctx.strokeStyle = C.hair
        ctx.lineWidth = 1
        ctx.beginPath()
        ctx.moveTo(PAD + ctx.measureText(DOMESTIC_LABEL).width + 2 * DOMESTIC_LABEL.length + 16, op.y - 7)
        ctx.lineTo(RIGHT, op.y - 7)
        ctx.stroke()
        break
      }

      case 'domesticHeadline': {
        ctx.textAlign = 'left'
        ctx.fillStyle = C.ink
        ctx.font = `600 ${M.domesticHeadlineSize}px ${FONT}`
        op.lines.forEach((line, i) =>
          ctx.fillText(line, PAD, op.y + i * M.domesticHeadlineLh),
        )
        break
      }

      case 'rule': {
        ctx.strokeStyle = C.hair
        ctx.lineWidth = 1
        ctx.beginPath()
        ctx.moveTo(PAD, op.y)
        ctx.lineTo(RIGHT, op.y)
        ctx.stroke()
        break
      }

      case 'topicName': {
        // 细长竖条当段落标记：比色块安静，又能在滚动时一眼找到下一节
        ctx.fillStyle = C.accent
        ctx.fillRect(PAD, op.y - M.topicNameSize + 6, 4, M.topicNameSize - 2)
        ctx.textAlign = 'left'
        ctx.fillStyle = C.ink
        ctx.font = `700 ${M.topicNameSize}px ${FONT}`
        ctx.fillText(op.text, PAD + 20, op.y)
        break
      }

      case 'summary': {
        ctx.textAlign = 'left'
        ctx.fillStyle = C.ink2
        ctx.font = `400 ${M.topicSize}px ${FONT}`
        op.lines.forEach((line, i) => ctx.fillText(line, PAD, op.y + i * M.topicLh))
        break
      }

      case 'fact': {
        // 符号画成一个实心圆点，不用「·」字符：字形的紧排随字体不同，
        // 实测会贴到第一个字上（「·天岳先进」读起来像一个字）。
        // 画圆点的落点与字体完全解耦，任何环境都一致。
        ctx.fillStyle = C.ink3
        ctx.beginPath()
        ctx.arc(PAD + M.factDotX, op.y - 8, 3, 0, Math.PI * 2)
        ctx.fill()
        ctx.textAlign = 'left'
        ctx.fillStyle = C.ink
        ctx.font = `400 ${M.factSize}px ${FONT}`
        op.lines.forEach((line, i) =>
          ctx.fillText(line, PAD + M.factIndent, op.y + i * M.factLh),
        )
        break
      }
    }
  }

  // ── 页脚 ──
  ctx.strokeStyle = C.hair
  ctx.lineWidth = 1
  ctx.beginPath()
  ctx.moveTo(PAD, footerY)
  ctx.lineTo(RIGHT, footerY)
  ctx.stroke()

  ctx.textAlign = 'left'
  ctx.fillStyle = C.ink3
  ctx.font = `400 20px ${FONT}`
  ctx.fillText('ReadFlow · 要闻速览', PAD, footerY + 44)
}

/** 导出 dataURL（PNG，标准 base64，Rust 侧可直接解码） */
export function cardToPng(canvas: HTMLCanvasElement): string {
  const url = canvas.toDataURL('image/png')
  return url.slice(url.indexOf(',') + 1)
}
