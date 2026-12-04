/**
 * 财务指标键 → 中文标签
 *
 * # 为什么需要两层
 * `metric_key` 是模型从文章里现场生成的（见 `research/extract.rs` 的抽取提示词），
 * 早期没有枚举约束，于是同一个意思能长出十几种写法：`capex` / `capex_2026` /
 * `quarterly_capex` / `annual_capex_guidance`。实测 429 条数据里有 282 个不同的键，
 * 靠人工补一张对照表只能覆盖 15%。
 *
 * 现在的策略分两层：
 * 1. **固定枚举**（[`METRIC_LABELS`]）——抽取端已收口到十几个标准键，命中即给出
 *    规范中文；这张表也是"哪些指标算标准财务口径"的唯一定义。
 * 2. **词根拼装**（[`ROOT_LABELS`]）——枚举收口前入库的老数据（以及模型偶尔自造的
 *    变体）按 `_` 拆词、逐词翻译后拼回去：`capex_2026` → 「2026年资本开支」。
 *
 * # 拼出来的标签不追求措辞最优
 * 「下期季度营收指引」不如「下季度营收指引」顺，但这块的目标是**不出现英文**、
 * 且能让人看懂是什么指标。为每个组合手写别名，成本远高于收益——真正需要精确
 * 措辞的指标，都应该进枚举表。
 *
 * # 边界
 * 中文键原样返回（模型已按新提示词用中文写）；实在拼不出来的（词根缺失）保留
 * 原词，结果是中英混排——比整条英文好，且能暴露词根表还缺什么。
 */

/** 标准指标键（与 `research/extract.rs` 的枚举一一对应） */
const METRIC_LABELS: Record<string, string> = {
  // 利润表
  revenue: '营收',
  revenue_growth: '营收增速',
  revenue_yoy: '营收同比',
  net_revenue: '净营收',
  sales: '销售额',
  income: '收入',
  gross_profit: '毛利',
  gross_margin: '毛利率',
  operating_profit: '营业利润',
  operating_margin: '营业利润率',
  net_profit: '净利润',
  net_profit_growth: '净利润增速',
  net_margin: '净利率',
  profit: '利润',
  eps: '每股收益',
  roe: '净资产收益率',
  roa: '总资产收益率',
  roi: '投资回报率',
  // 资产负债表
  market_cap: '总市值',
  market_value: '市值',
  total_assets: '总资产',
  total_liabilities: '总负债',
  total_equity: '净资产',
  debt_ratio: '资产负债率',
  // 估值
  pe: '市盈率',
  pb: '市净率',
  ps: '市销率',
  pct: '市现率',
  valuation: '估值',
  // 现金流
  capex: '资本开支',
  cash_flow: '现金流',
  free_cash_flow: '自由现金流',
  operating_cash_flow: '经营现金流',
  // 其他常用
  growth_rate: '增长率',
  growth: '增长',
  acquisition_price: '收购金额',
  investment_amount: '投资额',
  rd_spend: '研发费用',
  rd_expense: '研发费用',
  rd_intensity: '研发费用率',
  dividend: '股息',
  dividend_yield: '股息率',
  price_change: '股价涨跌幅',
  guidance: '业绩指引',
  users: '用户数',
  subscribers: '订阅用户数',
  mau: '月活用户',
  dau: '日活用户',
  orders: '订单数',
  shipments: '出货量',
  production: '产量',
}

/**
 * 词根表
 *
 * 只收"在中英混排的指标名里反复出现"的词。加词的门槛：出现在两条以上真实数据里，
 * 或属于财报的固定口径（`non_gaap`、`qoq` 这类）。专有名词（AWS / Azure / iPhone）
 * 保留原文，只做大小写规范化——译成中文反而不好认。
 */
const ROOT_LABELS: Record<string, string> = {
  // 财务主体
  revenue: '营收',
  sales: '销售额',
  income: '收入',
  profit: '利润',
  earning: '盈利',
  earnings: '盈利',
  eps: '每股收益',
  margin: '利润率',
  cash: '现金',
  flow: '流',
  capex: '资本开支',
  opex: '运营费用',
  debt: '债务',
  bond: '债券',
  loan: '贷款',
  ratio: '比率',
  rate: '率',
  valuation: '估值',
  cap: '市值',
  market: '市值',
  investment: '投资',
  investments: '投资',
  funding: '融资',
  issuance: '发行',
  buyback: '回购',
  donation: '捐赠',
  dividend: '股息',
  loss: '亏损',
  cost: '成本',
  expense: '费用',
  rnd: '研发',
  asset: '资产',
  assets: '资产',
  liability: '负债',
  liabilities: '负债',
  equity: '权益',
  salary: '薪资',
  stolen: '被盗',
  subsidy: '补贴',
  wealth: '财富',
  shareholder: '股东',
  shareholders: '股东',
  return: '回报',
  // 动作与方向
  growth: '增长',
  change: '变动',
  drop: '下跌',
  rise: '上涨',
  fall: '下跌',
  ytd: '年初至今',
  // 市场表现与规模
  stock: '股价',
  price: '价格',
  scale: '规模',
  guidance: '指引',
  forecast: '预测',
  target: '目标',
  range: '区间',
  percent: '幅度',
  amount: '金额',
  size: '规模',
  total: '合计',
  // 修饰
  net: '净',
  gross: '毛利',
  operating: '经营',
  free: '自由',
  adjusted: '调整后',
  revised: '修订后',
  original: '原始',
  annual: '全年',
  annualized: '年化',
  quarterly: '单季',
  start: '起点',
  end: '终点',
  quarter: '季度',
  previous: '上期',
  prior: '上期',
  current: '本期',
  next: '下期',
  yoy: '同比',
  mom: '环比',
  qoq: '环比',
  // 业务口径
  cloud: '云',
  data: '数据',
  center: '中心',
  centre: '中心',
  subsidiaries: '子公司',
  subsidiary: '子公司',
  us: '美国',
  employee: '员工',
  headcount: '员工数',
  count: '数量',
  share: '股份',
  order: '订单',
  orders: '订单',
  output: '产量',
  input: '投入',
  shipment: '出货量',
  shipments: '出货量',
  commitment: '承诺',
  source: '来源',
  time: '时间',
  commitments: '承诺',
  term: '期限',
  period: '期间',
  short: '短期',
  long: '长期',
  million: '百万',
  billion: '十亿',
  per: '每',
  // 专名
  aws: 'AWS',
  azure: 'Azure',
  iphone: 'iPhone',
  google: '谷歌',
}

/** 季度/年份写法：这些词要提到最前面（`capex_2026` → 「2026年资本开支」） */
const QUARTER_LABELS: Record<string, string> = {
  q1: '第一季度',
  q2: '第二季度',
  q3: '第三季度',
  q4: '第四季度',
  '1q': '第一季度',
  '2q': '第二季度',
  '3q': '第三季度',
  '4q': '第四季度',
  h1: '上半年',
  h2: '下半年',
}

/**
 * 指标键 → 界面标签
 *
 * 命中枚举表用规范中文；否则按词根拼装；中文键原样返回。
 */
export function metricLabel(key: string): string {
  const hit = METRIC_LABELS[key]
  if (hit) return hit
  return translateKey(key)
}

/**
 * 按词根把英文键拼成中文
 *
 * 两条规则：
 * - 季度与年份前置（英文里 `q3_revenue` 是「第三季度的营收」，中文语序也前置）；
 * - 其余保持原词序——`revenue_yoy` → 「营收同比」，反过来的「同比营收」不成词。
 */
function translateKey(key: string): string {
  if (!key) return key
  // 已经是中文（新提示词下模型会这么写）就不再处理，但「Q3营收」这种
  // 中英混写要先把季度前缀换掉
  if (/[\u4e00-\u9fff]/.test(key)) {
    return key.replace(/^[Qq]([1-4])/, (_, n: string) => QUARTER_LABELS[`q${n}`])
  }

  const tokens = key
    .toLowerCase()
    .split(/[_\-\s/]+/)
    .filter(Boolean)
  if (!tokens.length) return key

  const head: string[] = []
  const body: string[] = []
  for (const t of tokens) {
    const quarter = QUARTER_LABELS[t]
    if (quarter) {
      head.push(quarter)
      continue
    }
    if (/^(19|20)\d{2}$/.test(t)) {
      head.push(`${t}年`)
      continue
    }
    // 「股价价格」「短期期限」这类重复：前一个词已经把限定语说完了，紧接的
    // 通用名词不再叠加
    const prev = body[body.length - 1]
    if (t === 'price' && prev === '股价') continue
    if (t === 'term' && (prev === '短期' || prev === '长期')) continue
    body.push(ROOT_LABELS[t] ?? t)
  }

  let out = ''
  for (const part of [...head, ...body]) {
    if (!out) {
      out = part
      continue
    }
    // 只有中英/数字交界处补空格：中文之间加空格会读成两个词
    const glue = /[A-Za-z0-9]$/.test(out) || /^[A-Za-z0-9]/.test(part) ? ' ' : ''
    out += glue + part
  }
  return out || key
}
