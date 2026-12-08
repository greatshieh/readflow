/**
 * 来源档（界面上叫「置信度」）的展示映射
 *
 * 四档是**来源一手性**的排序，不是概率。界面上永远不出现百分比：给 0.87 这种
 * 数字等于把"我认为"包装成"测量结果"——模型给不出来，用户也无从核查。
 *
 * 空串是**未判定**，与"最低档"是两件事：没人判过 ≠ 判成了新闻转述。
 * 所有函数都把空串当作独立状态处理，不要让它落进任何一个 `||` 的兜底分支。
 */

/** 档位编码（与后端 `grade::GRADES` 一一对应，`none` 只用于筛选） */
export type GradeCode = 'announcement' | 'kol' | 'report' | 'repost' | 'local'

export interface GradeOption {
  /** 下拉值；`none` 是「未判定」的筛选哨兵，不会写进库 */
  value: string
  /**
   * 两字缩写（事件行左侧固定宽度列）
   *
   * 全都取两个字是硬要求：那一列宽度恒定，字数一变，每行正文的起始位置
   * 就跟着漂，扫读时找不到落点。
   */
  short: string
  /** 全称 */
  label: string
  /** 一句话说明这一档是什么意思 */
  hint: string
}

/**
 * 按优先级排列：公司公告 > 大V评论 > 新闻报道 > 新闻转述
 *
 * 顺序即用户最可能需要的顺序（找一手信息时从前往后看），也是筛选下拉的排列。
 * 「本机资料」排在四档之后：它是用户自己拿进来的材料，不属于外部证据链。
 */
export const GRADE_OPTIONS: GradeOption[] = [
  {
    value: 'announcement',
    short: '公告',
    label: '公司公告',
    hint: '公司自己发布的公告、招股书、定期报告'
  },
  {
    value: 'kol',
    short: '大V',
    label: '大V评论',
    hint: '个人观点、专栏、访谈中的主观判断'
  },
  {
    value: 'report',
    short: '报道',
    label: '新闻报道',
    hint: '媒体或机构撰写的新闻报道'
  },
  {
    value: 'repost',
    short: '转述',
    label: '新闻转述',
    hint: '明确标注转载、援引、转述他家的稿件'
  },
  {
    value: 'local',
    short: '本机',
    label: '本机资料',
    hint: '你自己纳入的笔记或导入的文件'
  }
]

/** 筛选下拉多一项「未判定」——它是用户会主动找的状态（待补判） */
export const GRADE_FILTER_OPTIONS: GradeOption[] = [
  ...GRADE_OPTIONS,
  {
    value: 'none',
    short: '未判',
    label: '未判定',
    hint: '没有任何人（规则、模型、人）给出过结论'
  }
]

const BY_LABEL: Record<string, string> = {
  manual: '你判的',
  rule: '规则判的',
  ai: '模型判的',
  system: '固定档'
}

/** 两字缩写；空串 → 「未判」 */
export function gradeShort(code: string): string {
  return GRADE_OPTIONS.find((o) => o.value === code)?.short ?? '未判'
}

/** 全称；空串 → 「未判定」 */
export function gradeLabel(code: string): string {
  return GRADE_OPTIONS.find((o) => o.value === code)?.label ?? '未判定'
}

/** 谁判的；空串 → 空（调用方不要显示这一行） */
export function gradeByLabel(by: string): string {
  return BY_LABEL[by] ?? ''
}
