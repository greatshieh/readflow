<template>
  <!-- 右侧抽屉：研究助手
       非模态浮层——不铺遮罩、不抢焦点，用户可以一边看它答题、一边继续滚正文。
       右侧常驻面板不需要"你必须先处理我"这层含义，遮罩反而会挡住它引用的文章。
       Teleport 到 body：.app 上有 zoom（界面字号设置），项目里其余 8 个浮层
       全部挂在 body，正是为了躲开那个缩放容器。 -->
  <Teleport to="body">
    <Transition name="ad-slide">
      <aside v-if="store.open" class="ad" aria-label="研究助手">
        <!-- 头部：标题 + 运行计数 + 清空 / 关闭。
             标题下面那行小字是"它到底能做什么"，因为一个空白输入框无法自证能力边界。 -->
        <header class="ad-head">
          <div class="ad-id">
            <span class="ad-mark" aria-hidden="true"></span>
            <div class="ad-id-text">
              <h2 class="ad-title">研究助手</h2>
              <p class="ad-sub">会自己查本机文章、事件、论点与笔记，再作答</p>
            </div>
          </div>
          <div class="ad-head-actions">
            <button
              class="ad-icon-btn"
              :class="{ 'is-on': store.view === 'trace' }"
              type="button"
              :title="store.view === 'trace' ? '返回问答' : '查看运行轨迹'"
              :aria-label="store.view === 'trace' ? '返回问答' : '查看运行轨迹'"
              :aria-pressed="store.view === 'trace'"
              @click="store.setView(store.view === 'trace' ? 'chat' : 'trace')"
            >
              <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75">
                <polyline points="3 17 9 11 13 15 21 7"></polyline>
                <polyline points="15 7 21 7 21 13"></polyline>
              </svg>
            </button>
            <button
              class="ad-icon-btn"
              :class="{ 'is-on': store.view === 'proposal' }"
              type="button"
              :title="
                store.view === 'proposal'
                  ? '返回问答'
                  : `待确认建议${store.proposals.length ? `（${store.proposals.length} 条）` : ''}`
              "
              :aria-label="`待确认建议，当前 ${store.proposals.length} 条`"
              :aria-pressed="store.view === 'proposal'"
              @click="store.setView(store.view === 'proposal' ? 'chat' : 'proposal')"
            >
              <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75">
                <path d="M4 5h16v14H4z"></path>
                <path d="M8 12l2.5 2.5L16 9"></path>
              </svg>
              <!-- 角标只在本面未展开时出现：已经站在待确认面上，"还有 N 条"是废话 -->
              <span v-if="store.proposals.length && store.view !== 'proposal'" class="ad-badge">
                {{ store.proposals.length > 99 ? '99+' : store.proposals.length }}
              </span>
            </button>
            <button
              v-if="store.turns.length && store.view === 'chat'"
              class="ad-icon-btn"
              type="button"
              title="清空记录"
              aria-label="清空记录"
              @click="store.clear()"
            >
              <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75">
                <polyline points="3 6 5 6 21 6"></polyline>
                <path d="M19 6l-1 14a2 2 0 0 1-2 2H8a2 2 0 0 1-2-2L5 6"></path>
                <path d="M10 11v6M14 11v6"></path>
              </svg>
            </button>
            <button
              class="ad-icon-btn"
              type="button"
              title="关闭（Esc）"
              aria-label="关闭"
              @click="store.closeDrawer()"
            >
              <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75">
                <line x1="18" y1="6" x2="6" y2="18"></line>
                <line x1="6" y1="6" x2="18" y2="18"></line>
              </svg>
            </button>
          </div>
        </header>

        <!-- 正文区：问答面（空态 / 记录 / 在途）与轨迹面二选一 -->
        <div ref="scrollEl" class="ad-body">
          <template v-if="store.view === 'chat'">
          <!-- 空态：不写"我能帮你做什么"这种广告词，直接给三个真能答的问题 -->
          <div v-if="!store.turns.length" class="ad-empty">
            <p class="ad-empty-lead">问它一句，它会先查数据再回答。</p>
            <ul class="ad-chips">
              <li v-for="s in SUGGESTIONS" :key="s">
                <button class="ad-chip" type="button" :disabled="store.busy" @click="askWith(s)">
                  {{ s }}
                </button>
              </li>
            </ul>
            <p class="ad-empty-note">答案只依据本机已入库的文章、事件、论点与笔记，查不到会直接说查不到。</p>
          </div>

          <!-- 问答记录：一问一答成组，元信息贴在答句下方 -->
          <article v-for="(t, i) in store.turns" :key="i" class="ad-turn">
            <p class="ad-q">{{ t.question }}</p>
            <!-- 答案走项目自带的 renderMarkdown（已转义、仅保留安全标签），
                 模型输出的列表 / 加粗才有层次；纯文本渲染会把结构化结论摊成一坨。 -->
            <div v-if="t.error" class="ad-a ad-a--err">{{ t.answer }}</div>
            <div v-else class="ad-a ad-md" v-html="renderMarkdown(t.answer)"></div>
            <p v-if="t.report" class="ad-meta">
              <!-- 整行可点：跳去这次运行的轨迹。title 里放完整 id，便于复制去查库 -->
              <button
                class="ad-meta-btn"
                type="button"
                :title="`查看轨迹 ${t.report.traceId}`"
                @click="store.showTrace(t.report.traceId)"
              >
                <span class="ad-num">{{ t.report.steps }}</span> 步
                <span class="ad-dot" aria-hidden="true">·</span>
                <span class="ad-num">{{ formatTokens(t.report.totalTokens) }}</span> tokens
                <span class="ad-dot" aria-hidden="true">·</span>
                <span class="ad-num">{{ formatElapsed(t.report.elapsedMs) }}</span>
              </button>
              <!-- 未完整作答时把原因摆出来，否则用户会把"只答了一半"当成模型敷衍 -->
              <span v-if="!t.report.complete" class="ad-stop">
                {{ stopReasonLabel(t.report.stopReason) }}
              </span>
              <!-- 来源是代码补的：不提示的话，用户会以为末尾「本次查阅」是模型自己标的 -->
              <span v-if="t.report.citationsAdded" class="ad-cite-hint" title="模型未逐句标注来源，末尾的出处由系统按本次实际查阅记录补充">
                来源系统补充
              </span>
              <!-- 数字对不上查阅记录：与「来源系统补充」并列显示，两件事互不覆盖 -->
              <span
                v-if="t.report.unverifiedCount > 0"
                class="ad-cite-hint ad-unverified-hint"
                :title="`答案里有 ${t.report.unverifiedCount} 处数字在本次查阅记录中找不到出处，已标注〔未核实〕`"
              >
                {{ t.report.unverifiedCount }} 处数字待核
              </span>
              <!-- 存为笔记：只在这一轮真的答完后才给。失败的轮次存进去是一篇废纸，
                   用户过半年翻到会以为是当时的结论 -->
              <button
                v-if="!t.error && t.answer.trim()"
                class="ad-meta-btn ad-save-note"
                type="button"
                :disabled="savingTurn >= 0"
                :title="savingTurn === i ? '正在写入' : '把这一轮存成一篇笔记（落在笔记根目录）'"
                @click="saveAsNote(t, i)"
              >
                {{ savingTurn === i ? '保存中…' : '存为笔记' }}
              </button>
            </p>
          </article>

          <!-- 在途提示：约 150 秒硬上限、且没有流式输出，秒表是唯一诚实的进度信号 -->
          <div v-if="store.busy" class="ad-running">
            <span class="ad-spinner" aria-hidden="true"></span>
            <span>正在执行任务…</span>
            <span class="ad-num ad-running-sec">{{ elapsedSec }}s</span>
          </div>
          </template>

          <!-- 轨迹面：最近 30 次运行。点一行展开该次的逐步调用 -->
          <template v-else-if="store.view === 'trace'">
            <p v-if="store.tracesError" class="ad-tr-err">{{ store.tracesError }}</p>
            <p v-else-if="store.tracesLoading && !store.traces.length" class="ad-tr-hint">
              正在读取运行记录…
            </p>
            <p v-else-if="!store.traces.length" class="ad-tr-hint">
              还没有运行记录。问一个问题之后，这里会留下每次调用了哪些工具、花了多少 token。
            </p>

            <ul v-else class="ad-tr-list">
              <li v-for="tr in store.traces" :key="tr.traceId" class="ad-tr-item">
                <button
                  class="ad-tr-row"
                  type="button"
                  :aria-expanded="store.detail?.summary.traceId === tr.traceId"
                  @click="store.openTrace(tr.traceId)"
                >
                  <span class="ad-tr-status" :class="`is-${tr.status}`">
                    {{ traceStatusLabel(tr.status) }}
                  </span>
                  <span class="ad-tr-q">{{ tr.question || '(空问题)' }}</span>
                  <span class="ad-tr-facts">
                    <span class="ad-num">{{ tr.steps }}</span> 步
                    <span class="ad-dot" aria-hidden="true">·</span>
                    <span class="ad-num">{{ formatTokens(tr.totalTokens) }}</span> tokens
                    <span v-if="tr.durationMs !== null" class="ad-dot" aria-hidden="true">·</span>
                    <span v-if="tr.durationMs !== null" class="ad-num">
                      {{ formatElapsed(tr.durationMs) }}
                    </span>
                  </span>
                  <span class="ad-tr-time">{{ formatTime(tr.startedAt) }}</span>
                </button>

                <!-- 展开区：仅在当前展开项上渲染，避免 30 条全挂 DOM -->
                <div v-if="store.detail?.summary.traceId === tr.traceId" class="ad-tr-detail">
                  <p v-if="store.detailError" class="ad-tr-err">{{ store.detailError }}</p>
                  <p v-else-if="store.detailLoading" class="ad-tr-hint">正在读取步骤…</p>
                  <p v-else-if="!store.detail?.steps.length" class="ad-tr-hint">
                    这次没有调用任何工具——模型直接作答了，或者第一轮就失败了。
                  </p>
                  <ol v-else class="ad-steps">
                    <li
                      v-for="s in store.detail.steps"
                      :key="s.step"
                      class="ad-step"
                      :class="{ 'is-fail': !s.ok }"
                    >
                      <span class="ad-step-no">{{ s.step }}</span>
                      <div class="ad-step-main">
                        <p class="ad-step-head">
                          <code class="ad-step-tool">{{ s.tool }}</code>
                          <span class="ad-num ad-step-dur">{{ s.durationMs }}ms</span>
                          <span v-if="!s.ok" class="ad-step-kind">
                            {{ errorKindLabel(s.errorKind) }}
                          </span>
                        </p>
                        <p class="ad-step-args" :title="s.args">{{ s.args }}</p>
                      </div>
                    </li>
                  </ol>
                  <p v-if="store.detail?.summary.error" class="ad-tr-err">
                    失败原因：{{ store.detail.summary.error }}
                  </p>
                  <p class="ad-tr-id">trace {{ store.detail?.summary.traceId }}</p>
                </div>
              </li>
            </ul>
          </template>

          <!-- 待确认面：助手只提建议，采纳后前端才调业务命令落库。
               反驳证据单独置顶一组——它是最容易被整体通过时顺手漏掉的一类。 -->
          <template v-else>
            <p v-if="store.proposalsError" class="ad-tr-err">{{ store.proposalsError }}</p>
            <p v-else-if="store.proposalsLoading && !store.proposals.length" class="ad-tr-hint">
              正在读取待确认建议…
            </p>

            <div v-else-if="!store.proposals.length" class="ad-empty">
              <p class="ad-empty-lead">没有待确认的建议。</p>
              <p class="ad-empty-note">
                助手在问答里提出的论点、证据与覆盖建议会先落在这里，你逐条采纳后才会写进台账。
                超过 14 天没处理会自动失效，不会悄悄写库。
              </p>
            </div>

            <template v-else>
              <p v-if="store.decisionNote" class="ad-pr-note">{{ store.decisionNote }}</p>

              <!-- 两级确认：计划卡与事件修正不可批量通过，只能逐条审；
                   其余低风险提案可批量处理，减少确认流膨胀 -->
              <div class="ad-pr-toolbar">
                <span class="ad-pr-toolbar-hint">
                  台账写入逐条审核；本地文件与命令操作可一键撤销
                </span>
                <div class="ad-pr-toolbar-actions">
                  <button
                    v-if="batchSafeIds.length > 1"
                    class="ad-pr-btn is-accept"
                    type="button"
                    :disabled="store.busy"
                    @click="store.decideBatch(batchSafeIds, true)"
                  >批量采纳 {{ batchSafeIds.length }}</button>
                  <button
                    v-if="batchSafeIds.length > 1"
                    class="ad-pr-btn"
                    type="button"
                    :disabled="store.busy"
                    @click="store.decideBatch(batchSafeIds, false)"
                  >批量忽略</button>
                  <button
                    class="ad-pr-trace"
                    type="button"
                    title="清除会话状态卡（只清引用与上下文，不删问答与台账）"
                    @click="store.clearSessionMemory()"
                  >清除会话记忆</button>
                </div>
              </div>

              <section v-for="g in proposalGroups" :key="g.key" class="ad-pr-group">
                <h3 class="ad-pr-group-head" :class="{ 'is-oppose': g.key === 'oppose' }">
                  <span>{{ g.title }}</span>
                  <span class="ad-num">{{ g.items.length }}</span>
                </h3>
                <p class="ad-pr-group-hint">{{ g.hint }}</p>

                <ul class="ad-pr-list">
                  <li v-for="p in g.items" :key="p.id" class="ad-pr-card">
                    <div class="ad-pr-top">
                      <span v-if="p.entityName" class="ad-pr-entity">{{ p.entityName }}</span>
                      <span v-if="p.kind === 'evidence'" class="ad-pr-stance">
                        {{ stanceLabel(p.payload.stance) }}
                      </span>
                      <span class="ad-pr-time">{{ formatTime(p.createdAt) }}</span>
                    </div>

                    <!-- 每类提案只显示"确认前必须看的那一句"，其余参数折进下面的 facts -->
                    <p v-if="p.kind === 'thesis'" class="ad-pr-main">{{ p.payload.statement }}</p>
                    <p v-else-if="p.kind === 'evidence'" class="ad-pr-main">
                      <template v-if="p.payload.note">{{ p.payload.note }}</template>
                      <template v-else>挂一条证据，未写说明</template>
                    </p>
                    <p v-else-if="p.kind === 'coverage'" class="ad-pr-main">{{ p.payload.reason }}</p>
                    <p v-else-if="p.kind === 'event_fix'" class="ad-pr-main">
                      事件 #{{ p.payload.eventId }}：{{ eventFixSummary(p.payload) }}
                    </p>
                    <p v-else-if="p.kind === 'entity_alias'" class="ad-pr-main">
                      给「{{ p.entityName || `#${p.payload.entityId}` }}」补
                      {{ (p.payload.aliases || []).join('、') }}
                    </p>
                    <p v-else-if="p.kind === 'topic'" class="ad-pr-main">
                      新建主题「{{ p.payload.name }}」
                    </p>
                    <p v-else-if="p.kind === 'plan'" class="ad-pr-main">
                      {{ p.payload.impact || '自动执行计划（待审核）' }}
                    </p>
                    <p v-else-if="p.kind === 'install_skill'" class="ad-pr-main">
                      安装 Skill「{{ p.payload.name || '以 SKILL.md 声明为准' }}」
                    </p>
                    <p v-else-if="p.kind === 'import_mcp'" class="ad-pr-main">
                      从 JSON 导入 MCP 服务配置
                    </p>
                    <p v-else class="ad-pr-main">
                      {{ p.payload.patch?.reason || '（未写变更理由）' }}
                    </p>

                    <dl class="ad-pr-facts">
                      <template v-if="p.kind === 'thesis'">
                        <div><dt>建议置信</dt><dd>{{ p.payload.confidence }} / 5</dd></div>
                      </template>
                      <template v-else-if="p.kind === 'evidence'">
                        <div><dt>来源</dt><dd>{{ evidenceSourceLabel(p.payload) }}</dd></div>
                        <div><dt>论点</dt><dd>#{{ p.payload.thesisId }}</dd></div>
                      </template>
                      <template v-else-if="p.kind === 'coverage'">
                        <div><dt>层级</dt><dd>{{ tierLabel(p.payload.tier) }}</dd></div>
                        <div>
                          <dt>退出条件</dt>
                          <dd :class="{ 'is-warn': !p.payload.exitCondition }">
                            {{ p.payload.exitCondition || '未写——以后没有退出依据' }}
                          </dd>
                        </div>
                      </template>
                      <template v-else-if="p.kind === 'event_fix'">
                        <div><dt>事件</dt><dd>#{{ p.payload.eventId }}</dd></div>
                        <div>
                          <dt>类型</dt>
                          <dd>
                            {{ p.payload.before?.eventType || '（原值缺失）' }}
                            <template v-if="p.payload.eventType"> → {{ p.payload.eventType }}</template>
                            <!-- 新类型必须显式标红：它会进你的分类体系，以后抽取都按它算 -->
                            <span v-if="p.payload.newEventType" class="ad-pr-newtype">
                              新类型 · 会写入事件类型表
                            </span>
                          </dd>
                        </div>
                        <div v-if="p.payload.fact">
                          <dt>事实</dt>
                          <dd>{{ p.payload.fact }}</dd>
                        </div>
                        <div v-if="p.payload.eventDate">
                          <dt>日期</dt><dd>{{ p.payload.eventDate }}</dd>
                        </div>
                      </template>
                      <template v-else-if="p.kind === 'entity_alias'">
                        <div><dt>实体</dt><dd>#{{ p.payload.entityId }}</dd></div>
                        <div><dt>新增</dt><dd>{{ (p.payload.aliases || []).join('、') }}</dd></div>
                      </template>
                      <template v-else-if="p.kind === 'topic'">
                        <div>
                          <dt>定义</dt>
                          <dd :class="{ 'is-warn': !p.payload.definition }">
                            {{ p.payload.definition || '未写——以后抽取只能靠名字判断归属' }}
                          </dd>
                        </div>
                        <div>
                          <dt>生效</dt>
                          <dd>从下次抽取起，历史文章不追溯归属</dd>
                        </div>
                      </template>
                      <template v-else-if="p.kind === 'plan'">
                        <div><dt>步骤</dt><dd>{{ (p.payload.steps || []).length }} 步</dd></div>
                        <div><dt>预计</dt><dd>{{ p.payload.estimate || '未估算' }}</dd></div>
                        <div><dt>写入</dt><dd>批准计划只入队，每步仍须逐条确认</dd></div>
                      </template>
                      <template v-else-if="p.kind === 'install_skill' || p.kind === 'import_mcp'">
                        <div><dt>来源</dt><dd class="ad-pr-url">{{ p.payload.url }}</dd></div>
                        <div><dt>状态</dt><dd>确认后重新拉取并校验，默认禁用，需到「设置 → 外部能力」手动启用</dd></div>
                      </template>
                      <template v-else>
                        <div><dt>论点</dt><dd>#{{ p.payload.id }}</dd></div>
                        <div><dt>改动</dt><dd>{{ patchSummary(p.payload.patch) }}</dd></div>
                      </template>
                    </dl>

                    <p class="ad-pr-why"><span class="ad-pr-why-tag">依据</span>{{ p.rationale }}</p>

                    <div class="ad-pr-actions">
                      <button
                        class="ad-pr-btn is-accept"
                        type="button"
                        :disabled="!!store.decidingId"
                        @click="store.decideProposal(p.id, true)"
                      >
                        {{ store.decidingId === p.id ? '处理中…' : '采纳' }}
                      </button>
                      <button
                        class="ad-pr-btn"
                        type="button"
                        :disabled="!!store.decidingId"
                        @click="store.decideProposal(p.id, false)"
                      >
                        忽略
                      </button>
                      <button
                        v-if="p.traceId"
                        class="ad-pr-trace"
                        type="button"
                        :title="`查看产生这条建议的运行 ${p.traceId}`"
                        @click="store.showTrace(p.traceId)"
                      >
                        看运行
                      </button>
                    </div>
                  </li>
                </ul>
              </section>

              <!-- 本地操作：助手直接写文件 / 执行命令的留痕，可一键撤销 -->
              <section class="ad-local">
                <h4 class="ad-local-title">本地操作 <span class="ad-num">{{ store.localActions.length }}</span></h4>
                <p v-if="store.localActionError" class="ad-tr-err">{{ store.localActionError }}</p>
                <p v-else-if="!store.localActions.length" class="ad-tr-hint">
                  还没有本地文件 / 命令操作。
                </p>
                <ul v-else class="ad-local-list">
                  <li v-for="a in store.localActions" :key="a.id" class="ad-local-item">
                    <div class="ad-local-main">
                      <span class="ad-local-tag">{{ a.action }}</span>
                      <code class="ad-local-path">{{ a.command || a.targetPath || a.detail }}</code>
                    </div>
                    <button
                      v-if="!a.undoneAt && ['create', 'write', 'edit', 'mkdir'].includes(a.action)"
                      class="ad-pr-btn"
                      type="button"
                      :disabled="store.busy"
                      @click="store.undoLocalAction(a.id)"
                    >撤销</button>
                    <span v-else-if="a.undoneAt" class="ad-local-undone">已撤销</span>
                  </li>
                </ul>
              </section>
            </template>
          </template>
        </div>

        <!-- 输入区：Enter 发送 / Shift+Enter 换行。轨迹面下收起——那里没有可问的对象 -->
        <footer v-if="store.view === 'chat'" class="ad-foot">
          <!-- 输入 `/` 选择已启用的 Skill：选中后挂胶囊，发送时确定性注入 SKILL.md -->
          <div v-if="slashOpen" class="ad-slash" role="listbox" aria-label="选择 Skill">
            <div v-if="!slashMatches.length" class="ad-slash-empty">
              没有匹配的已启用 Skill。可在「设置 → 外部能力」里启用，或直接输入问题。
            </div>
            <button
              v-for="(s, i) in slashMatches"
              :key="s.name"
              type="button"
              role="option"
              :aria-selected="i === slashIndex"
              class="ad-slash-item"
              :class="{ 'is-active': i === slashIndex }"
              @mousedown.prevent="pickSkill(s.name)"
            >
              <span class="ad-slash-name">/{{ s.name }}</span>
              <span class="ad-slash-desc">{{ s.description }}</span>
            </button>
          </div>
          <div v-if="activeSkill" class="ad-skill-chip">
            <span>/{{ activeSkill }}</span>
            <button
              type="button"
              aria-label="取消所选 Skill"
              :disabled="store.busy"
              @click="activeSkill = ''"
            >×</button>
          </div>
          <div class="ad-input-wrap">
            <textarea
              ref="inputEl"
              v-model="draft"
              class="ad-input"
              rows="2"
              :placeholder="activeSkill ? `按 /${activeSkill} 的说明补充任务…` : '问点具体的，例如：最近三天有哪些新事件？输入 / 调用 Skill'"
              :disabled="store.busy"
              @input="onDraftInput"
              @keydown="onKeydown"
              @compositionstart="onCompositionStart"
              @compositionend="onCompositionEnd"
            ></textarea>
            <button
              class="ad-send"
              type="button"
              :disabled="!canSend"
              :title="canSend ? '发送（Enter）' : '输入内容后发送'"
              aria-label="发送"
              @click="submit"
            >
              <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9">
                <path d="M12 19V5M5 12l7-7 7 7"></path>
              </svg>
            </button>
          </div>
          <p class="ad-foot-hint">
            <kbd class="ad-kbd">Enter</kbd> 发送
            <kbd class="ad-kbd">Shift</kbd>+<kbd class="ad-kbd">Enter</kbd> 换行
          </p>
        </footer>
      </aside>
    </Transition>
  </Teleport>
</template>

<script setup lang="ts">
/**
 * 研究助手抽屉
 *
 * # 职责
 * 只做三件事：把问题送进 `agent_ask`、把整轮结果画出来、把"为什么停"讲清楚。
 * 自主循环、工具选择、步数与预算全部在 Rust 侧（见 `src-tauri/src/agent/runner.rs`），
 * 本组件不含任何决策逻辑——前端一旦开始"决定调什么"，密钥隔离与可观测性就同时失效。
 *
 * # 为什么是非模态
 * 它引用的是同一个库里的文章与事件，用户看到一半的结论常常要回去翻原文。
 * 铺一层遮罩等于强迫"先聊完再看"，而这恰恰是研究工作流里不存在的顺序。
 * 代价是没有"点击外部关闭"，所以关闭入口做成两个：右上角按钮与 Esc。
 *
 * # 为什么没有停止按钮
 * 后端循环内没有取消检查点，请求发出后必然跑满（硬上限 90 秒）。
 * 摆一个按了无效的停止键比不摆更糟：用户会以为这部分请求被省下了。
 * 在途期间改为显示秒表 + 禁用输入，把"它还在跑"这件事说实。
 *
 * # 为什么没有逐字流式
 * 循环的中间回合需要完整 `tool_calls` 与 usage，流式只会增加拼接复杂度；
 * 最终答案那一步的逐字体验属于后续优化。此处不伪造假进度。
 */

import { computed, nextTick, onMounted, onUnmounted, ref, watch } from 'vue'
import {
  useAgentStore,
  stopReasonLabel,
  traceStatusLabel,
  errorKindLabel,
  stanceLabel,
  type AgentTurn,
  type ProposalRow
} from '@/stores/agent'
import { renderMarkdown } from '@/utils/markdown'
import { useToastStore } from '@/stores/toast'
import { useNotesStore } from '@/stores/notes'
import { invoke } from '@tauri-apps/api/core'

const store = useAgentStore()
const toast = useToastStore()
const notesStore = useNotesStore()

/** 空态推荐问题：每条都对应一个真能答的工具，不举例答不了的 */
const SUGGESTIONS = [
  '今天入库了哪些文章？',
  '最近三天有哪些值得看的事件？',
  '储能相关的论点现在站得住吗？',
  '光伏这个标的的覆盖情况怎么样？',
]

const draft = ref('')
/** 输入框 DOM：抽屉打开时聚焦 */
const inputEl = ref<HTMLTextAreaElement | null>(null)
/** 记录区 DOM：新内容或状态变化时滚到底 */
const scrollEl = ref<HTMLElement | null>(null)

/** `/` 斜杠命令：输入行首 `/` 弹出已启用 Skill 列表 */
const activeSkill = ref('')
const slashOpen = ref(false)
const slashQuery = ref('')
const slashIndex = ref(0)
const slashMatches = computed(() => {
  const q = slashQuery.value.toLowerCase()
  return store.skills.filter((s) => s.name.toLowerCase().includes(q))
})

/** 是否可发送：有内容或已选 Skill，且当前没有在途请求（后端一次只跑一个循环） */
const canSend = computed(
  () => (draft.value.trim().length > 0 || activeSkill.value.length > 0) && !store.busy
)

/** 输入法组字状态：中文输入时 Enter 是"确认候选词"，不能当发送 */
let composing = false

/**
 * 行首输入 `/` 打开 Skill 菜单；输入空格或光标离开该片段即收起。
 * 只认行首（前面是空白或开头），避免在正文里打路径斜杠时误弹。
 */
function onDraftInput() {
  const el = inputEl.value
  const caret = el?.selectionStart ?? draft.value.length
  const before = draft.value.slice(0, caret)
  const m = before.match(/(?:^|\s)\/([^\s/]*)$/)
  if (m && !composing) {
    slashOpen.value = true
    slashQuery.value = m[1]
    slashIndex.value = 0
  } else {
    slashOpen.value = false
    slashQuery.value = ''
  }
}

function pickSkill(name: string) {
  const el = inputEl.value
  const caret = el?.selectionStart ?? draft.value.length
  const before = draft.value.slice(0, caret)
  const after = draft.value.slice(caret)
  const next = before.replace(/(?:^|\s)\/[^\s/]*$/, (full) =>
    full.replace(/\/[^\s/]*$/, '')
  )
  draft.value = next + after
  activeSkill.value = name
  slashOpen.value = false
  slashQuery.value = ''
  void nextTick(() => {
    inputEl.value?.focus()
    const pos = next.length
    inputEl.value?.setSelectionRange(pos, pos)
  })
}

/**
 * 输入法合成开始
 *
 * 只靠 `KeyboardEvent.isComposing` 在部分 WebView 上不可靠（WebKitGTK 会漏），
 * 因此额外维护一个本地标志，两者取或。
 */
function onCompositionStart() {
  composing = true
}

function onCompositionEnd() {
  composing = false
}

/**
 * 输入框键盘处理
 *
 * `/` 菜单打开时 ↑↓ 选择、Enter/Tab 选中、Esc 收起；
 * 否则 Enter 发送，Shift+Enter 换行，组字中的 Enter 一律放行。
 */
function onKeydown(e: KeyboardEvent) {
  if (slashOpen.value) {
    if (e.key === 'ArrowDown') {
      e.preventDefault()
      slashIndex.value = (slashIndex.value + 1) % Math.max(slashMatches.value.length, 1)
      return
    }
    if (e.key === 'ArrowUp') {
      e.preventDefault()
      const n = Math.max(slashMatches.value.length, 1)
      slashIndex.value = (slashIndex.value - 1 + n) % n
      return
    }
    if (e.key === 'Escape') {
      e.preventDefault()
      slashOpen.value = false
      return
    }
    if ((e.key === 'Enter' || e.key === 'Tab') && slashMatches.value.length && !composing) {
      e.preventDefault()
      pickSkill(slashMatches.value[slashIndex.value].name)
      return
    }
  }
  if (e.key !== 'Enter') return
  if (e.shiftKey) return
  if (composing || e.isComposing) return
  e.preventDefault()
  submit()
}

function submit() {
  if (!canSend.value) return
  const text = draft.value
  const skill = activeSkill.value
  draft.value = ''
  activeSkill.value = ''
  slashOpen.value = false
  void store.ask(text, skill)
}

function askWith(text: string) {
  void store.ask(text)
}

/**
 * 取走外部预填的问题
 *
 * 「事件行右键 → 让 Agent 改这条」把拼好的问题放进 store，这里取到输入框。
 * 取走后立即清空 store：留着的话，下次打开抽屉会把上一个事件的问题又灌进来，
 * 用户很可能在没注意的情况下把它发出去。
 */
watch(
  () => store.pendingQuestion,
  (text) => {
    if (!text) return
    draft.value = text
    store.pendingQuestion = ''
    void nextTick(() => {
      inputEl.value?.focus()
      // 光标放到末尾：预填的是前缀（"把事件 #123 改一下："），用户接着往下写
      const el = inputEl.value
      if (el) el.setSelectionRange(el.value.length, el.value.length)
    })
  },
  { immediate: true }
)

/** 正在存为笔记的轮次索引；-1 = 无在途保存 */
const savingTurn = ref(-1)

/**
 * 从答案里抽出引用标记，转成可点的行内链接
 *
 * 模型按规则 4 写的是 `[文章#12]` / `[事件#34]`。文章有 URI（`readflow://article/12`），
 * 事件没有——所以事件只保留纯文本，不编一个点不开的链接。
 * 去重按标记原文：同一篇文章被引用三次，引用区不该出现三行。
 */
function citationLines(answer: string): string[] {
  const seen = new Set<string>()
  const out: string[] = []
  const re = /\[(文章|事件)#(\d+)\]/g
  let m: RegExpExecArray | null
  while ((m = re.exec(answer)) !== null) {
    const [raw, kind, id] = m
    if (seen.has(raw)) continue
    seen.add(raw)
    out.push(kind === '文章' ? `- [${raw}](readflow://article/${id})` : `- ${raw}`)
  }
  return out
}

/**
 * 把一轮问答存成笔记
 *
 * 正文由前端拼（问题 / 结论 / 引用），frontmatter 由后端生成——`readflow_id`
 * 是笔记的稳定身份，前端自己编会与后端格式分叉。
 */
async function saveAsNote(turn: AgentTurn, index: number): Promise<void> {
  if (savingTurn.value >= 0) return
  savingTurn.value = index
  try {
    const q = turn.question.trim().replace(/\s+/g, ' ')
    // 标题取问题前 40 字：够区分，也不会把整段问题塞进文件名
    const title = `对话 · ${Array.from(q).slice(0, 40).join('')}`
    const parts: string[] = ['## 问题', '', turn.question.trim(), '', '## 结论', '', turn.answer.trim()]
    const cites = citationLines(turn.answer)
    if (cites.length) {
      parts.push('', '## 引用', '', ...cites)
    }
    if (turn.report?.traceId) {
      parts.push('', `> 由 ReadFlow 对话沉淀 · trace ${turn.report.traceId}`)
    }
    const rel = await invoke<string>('notes_save_digest', { title, body: parts.join('\n') })
    // 刷新列表：不刷新的话侧栏要等下次扫描才出现这篇，用户会以为没存上
    await notesStore.refresh(false)
    toast.show(`已存为笔记：${rel}`)
  } catch (e) {
    toast.show(String(e))
  } finally {
    savingTurn.value = -1
  }
}

async function scrollToBottom() {
  await nextTick()
  const el = scrollEl.value
  if (el) el.scrollTop = el.scrollHeight
}

/* ─── 在途秒表
   后端最长 90 秒、且不给任何中间事件。没有秒表时，20 秒后的界面与卡死无法区分。 */
/** 本轮开始时刻（毫秒）；0 = 未在跑 */
let startedAt = 0
let tickTimer: ReturnType<typeof setInterval> | null = null
const elapsedSec = ref(0)

function startTick() {
  startedAt = Date.now()
  elapsedSec.value = 0
  if (tickTimer) clearInterval(tickTimer)
  tickTimer = setInterval(() => {
    elapsedSec.value = Math.floor((Date.now() - startedAt) / 1000)
  }, 1000)
}

function stopTick() {
  if (tickTimer) {
    clearInterval(tickTimer)
    tickTimer = null
  }
}

watch(
  () => store.busy,
  (busy) => {
    if (busy) {
      startTick()
      void scrollToBottom()
    } else {
      stopTick()
      void scrollToBottom()
    }
  }
)

// 新记录出现时滚到底（busy 变 false 时也走这里，两处都滚一次是幂等的）
watch(() => store.turns.length, () => void scrollToBottom())

// 打开时聚焦输入框并落到底部：合上再打开应当接着上次的位置
watch(
  () => store.open,
  (open) => {
    if (!open) return
    void nextTick(() => inputEl.value?.focus())
    void scrollToBottom()
    // 顺带刷新待确认数量：角标要在抽屉打开的第一眼就准
    void store.loadProposals()
  }
)

onMounted(() => {
  if (store.open) {
    void nextTick(() => inputEl.value?.focus())
    void store.loadProposals()
  }
  // 抽屉打开时应用可能已在跑一轮（合上又打开），秒表要接上而不是从 0 开始
  if (store.busy) startTick()
})

onUnmounted(stopTick)

/**
 * 格式化 token 数
 *
 * 千位以上折成 k，避免元信息行被大数字撑开。
 */
function formatTokens(n: number): string {
  if (n < 1000) return String(n)
  return `${(n / 1000).toFixed(1)}k`
}

/**
 * 格式化耗时
 */
function formatElapsed(ms: number): string {
  const sec = Math.round(ms / 1000)
  if (sec < 60) return `${sec}s`
  return `${Math.floor(sec / 60)}m${sec % 60}s`
}

/**
 * 格式化轨迹时间
 *
 * 后端给的是带 Z 的 ISO 8601（见 `agent::history` 模块头），直接交给 Date 即可。
 * 只显示月日与时分：年份在"最近 30 次运行"这个范围内没有信息量。
 */
function formatTime(iso: string): string {
  const d = new Date(iso)
  if (Number.isNaN(d.getTime())) return iso
  const p = (n: number) => String(n).padStart(2, '0')
  return `${p(d.getMonth() + 1)}-${p(d.getDate())} ${p(d.getHours())}:${p(d.getMinutes())}`
}

/* ─── 待确认面
   分组的意义不是排版，是**防止整体通过时漏掉反驳**：反驳证据单独置顶一组，
   不与"补证据"混排，也不提供全选。 */

interface ProposalGroup {
  key: string
  title: string
  hint: string
  items: ProposalRow[]
}

/**
 * 按"确认时该怎么看"分组
 *
 * 顺序：反驳证据 → 新建论点 → 补证据 → 纳入覆盖 → 调整论点。
 * opposite 排第一，是因为它最容易被"我提的都对"这种默认心态跳过。
 */
const proposalGroups = computed<ProposalGroup[]>(() => {
  const pick = (fn: (p: ProposalRow) => boolean) => store.proposals.filter(fn)
  const groups: ProposalGroup[] = [
    {
      key: 'plan',
      title: '执行计划（先批计划卡）',
      hint: '批准计划只把步骤入队，不授权写业务表；随后再逐条审核每一步产生的提案。',
      items: pick((p) => p.kind === 'plan'),
    },
    {
      key: 'capability',
      title: '外部能力（Skill / MCP）',
      hint: '确认后会重新拉取并校验公开仓库文本，安装或导入后默认禁用，需到设置里手动启用。',
      items: pick((p) => p.kind === 'install_skill' || p.kind === 'import_mcp'),
    },
    {
      key: 'oppose',
      title: '反驳证据',
      hint: '会削弱已有判断。这类最容易被顺手漏掉，逐条过一遍。',
      items: pick((p) => p.kind === 'evidence' && p.payload.stance === 'oppose'),
    },
    {
      key: 'thesis',
      title: '新建论点',
      hint: '先看 statement 能不能被推翻，再看置信度。',
      items: pick((p) => p.kind === 'thesis'),
    },
    {
      key: 'evidence',
      title: '补证据',
      hint: '支持或部分支持的证据，可连着看。',
      items: pick((p) => p.kind === 'evidence' && p.payload.stance !== 'oppose'),
    },
    {
      key: 'coverage',
      title: '纳入覆盖',
      hint: '进清单意味着以后每天都要看它，先确认退出条件写得出来。',
      items: pick((p) => p.kind === 'coverage'),
    },
    {
      key: 'thesis_patch',
      title: '调整论点',
      hint: '改动会写进变更留痕，理由必须具体到某条证据。',
      items: pick((p) => p.kind === 'thesis_patch'),
    },
    {
      key: 'event_fix',
      title: '修正事件',
      hint: '抽取结果改的是事实本身，改完原文仍能对上才算改对。',
      items: pick((p) => p.kind === 'event_fix'),
    },
    {
      key: 'entity_alias',
      title: '补别名',
      hint: '别名会立刻影响后续抽取与事件归属，确认前先想清楚它是不是同一个东西。',
      items: pick((p) => p.kind === 'entity_alias'),
    },
    {
      key: 'topic',
      title: '新建主题',
      hint: '主题是「在看哪个问题」，不是一家公司。定义写不清，以后抽取就会把无关文章归进来。',
      items: pick((p) => p.kind === 'topic'),
    },
  ]
  return groups.filter((g) => g.items.length > 0)
})

/** 可批量审核的提案 id：与后端 BATCH_UNSAFE_KINDS 保持同源 */
const batchSafeIds = computed(() =>
  store.proposals
    .filter(
      (p) =>
        ![
          'event_fix',
          'plan',
          'propose_automation_task',
          'install_skill',
          'import_mcp',
        ].includes(p.kind)
    )
    .map((p) => p.id)
)

function tierLabel(tier: string): string {
  switch (tier) {
    case 'core':
      return '核心'
    case 'watch':
      return '观察'
    case 'exit':
      return '准备退出'
    default:
      return tier || '未指定'
  }
}

// eslint-disable-next-line @typescript-eslint/no-explicit-any
function evidenceSourceLabel(payload: Record<string, any>): string {
  const map: Record<string, string> = { event: '事件', highlight: '高亮', article: '文章' }
  const name = map[payload?.kind] ?? payload?.kind ?? '未知'
  if (payload?.refId === undefined || payload?.refId === null) return `${name}（缺 ID）`
  return `${name}#${payload.refId}`
}

// eslint-disable-next-line @typescript-eslint/no-explicit-any
function patchSummary(patch: Record<string, any> | undefined): string {
  if (!patch) return '（无改动）'
  const parts: string[] = []
  if (patch.status) parts.push(`状态→${patch.status}`)
  if (patch.confidence !== undefined) parts.push(`置信→${patch.confidence}`)
  if (patch.statement) parts.push('措辞有调整')
  return parts.length ? parts.join(' · ') : '（无改动）'
}

/**
 * 事件纠错的一行摘要
 *
 * 只列改了什么，不重复卡片 facts 里已经展示的新值。实体变化写成
 * `#旧 → #新`：卡片上不给这两个 ID 的话，用户无法判断"改到谁身上去了"。
 */
// eslint-disable-next-line @typescript-eslint/no-explicit-any
function eventFixSummary(payload: Record<string, any>): string {
  if (!payload) return '（无改动）'
  const parts: string[] = []
  if (payload.entityId) {
    parts.push(`实体 #${payload.before?.entityId ?? '?'} → #${payload.entityId}`)
  }
  if (payload.eventType) parts.push(`类型→${payload.eventType}`)
  if (payload.fact) parts.push('改事实描述')
  if (payload.eventDate) parts.push(`日期→${payload.eventDate}`)
  return parts.length ? parts.join(' · ') : '（无改动）'
}
</script>

<style scoped>
/* ── 抽屉外壳
   从标题栏下沿铺到底部状态栏上沿：上方要让出窗口控制按钮，下方要让出全局状态条。
   贴右边缘、只留左侧一道发丝线 + 一圈投影，与整屏内容分层但不切割窗口。 */
.ad {
  position: fixed;
  top: var(--tb-h);
  right: 0;
  bottom: var(--sbbar-h);
  width: 420px;
  max-width: 92vw;
  z-index: 600; /* 高于内容与分栏拖拽条，低于弹窗（900+）与命令面板（1000+） */
  display: flex;
  flex-direction: column;
  background: var(--surface);
  border-left: 1px solid var(--panel-border);
  box-shadow: var(--shadow-pop);
}

/* 入场：从右滑入。移出时稍快（--m-out），移入稍慢（--m-in）——离场拖沓最显廉价 */
.ad-slide-enter-active {
  transition: transform var(--m-in) var(--m-ease-out), opacity var(--m-in) var(--m-ease-out);
}
.ad-slide-leave-active {
  transition: transform var(--m-out) var(--m-ease-in), opacity var(--m-out) var(--m-ease-in);
}
.ad-slide-enter-from,
.ad-slide-leave-to {
  transform: translateX(16px);
  opacity: 0;
}

/* ── 头部  */
.ad-head {
  display: flex;
  align-items: flex-start;
  justify-content: space-between;
  gap: var(--sp-2);
  padding: var(--sp-3) var(--sp-3) var(--sp-15);
  border-bottom: 1px solid var(--border);
  flex-shrink: 0;
}

.ad-id {
  display: flex;
  align-items: flex-start;
  gap: var(--sp-15);
  min-width: 0;
}

/* 状态点：一枚 6px 的实心方块，作为"这是一个会自己动的东西"的唯一视觉信号，
   不用光晕 / 渐变——那类装饰在阅读器里只是噪音 */
.ad-mark {
  width: 6px;
  height: 6px;
  border-radius: 2px;
  background: var(--text-primary);
  margin-top: 7px;
  flex-shrink: 0;
}

.ad-id-text {
  min-width: 0;
}

.ad-title {
  margin: 0;
  font-size: var(--fs-sm);
  font-weight: 600;
  letter-spacing: var(--ls-base);
  color: var(--text-primary);
  line-height: 1.4;
}

.ad-sub {
  margin: 2px 0 0;
  font-size: var(--fs-xs);
  color: var(--text-tertiary);
  line-height: 1.4;
}

.ad-head-actions {
  display: flex;
  gap: var(--sp-1);
  flex-shrink: 0;
}

.ad-icon-btn {
  width: 26px;
  height: 26px;
  display: flex;
  align-items: center;
  justify-content: center;
  border: none;
  background: none;
  border-radius: var(--r-sm);
  color: var(--text-tertiary);
  cursor: pointer;
  transition:
    background var(--m-tap) var(--m-ease-out),
    color var(--m-tap) var(--m-ease-out);
}
.ad-icon-btn:hover {
  background: var(--fill);
  color: var(--text-primary);
}
.ad-icon-btn svg {
  width: 14px;
  height: 14px;
}

/* ── 记录区  */
.ad-body {
  flex: 1 1 auto;
  min-height: 0;
  overflow-y: auto;
  /* 右侧补滚动条等宽内边距：否则内容贴边、左边距看起来比右边大（同 --sb-w 约定） */
  padding: var(--sp-3) var(--sp-3) var(--sp-4);
  scrollbar-width: thin;
}

/* 空态 */
.ad-empty {
  padding: var(--sp-4) 0 var(--sp-2);
}
.ad-empty-lead {
  margin: 0 0 var(--sp-3);
  font-size: var(--fs-md);
  color: var(--text-secondary);
  line-height: 1.6;
}
.ad-chips {
  list-style: none;
  margin: 0 0 var(--sp-4);
  padding: 0;
  display: flex;
  flex-direction: column;
  gap: var(--sp-2);
  align-items: flex-start;
}
.ad-chip {
  max-width: 100%;
  text-align: left;
  padding: var(--sp-05) var(--sp-15);
  height: 30px;
  border: 1px solid var(--border);
  border-radius: var(--r-pill);
  background: none;
  color: var(--text-secondary);
  font-family: inherit;
  font-size: var(--fs-xs);
  cursor: pointer;
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
  transition:
    background var(--m-tap) var(--m-ease-out),
    border-color var(--m-tap) var(--m-ease-out),
    color var(--m-tap) var(--m-ease-out);
}
.ad-chip:hover:not(:disabled) {
  background: var(--fill);
  border-color: var(--panel-border);
  color: var(--text-primary);
}
.ad-chip:disabled {
  cursor: default;
  opacity: 0.5;
}
.ad-empty-note {
  margin: 0;
  font-size: var(--fs-xs);
  color: var(--text-tertiary);
  line-height: 1.6;
}

/* 一问一答 */
.ad-turn {
  padding: var(--sp-3) 0;
  border-bottom: 1px solid var(--border);
}
.ad-turn:last-of-type {
  border-bottom: none;
}

/* 问题：浅底胶囊，靠底色而不是缩进区分"这是我说的" */
.ad-q {
  margin: 0 0 var(--sp-2);
  padding: var(--sp-05) var(--sp-15);
  display: inline-block;
  max-width: 100%;
  background: var(--fill);
  border-radius: var(--r-md);
  font-size: var(--fs-xs);
  color: var(--text-secondary);
  line-height: 1.6;
  word-break: break-word;
}

/* 答案：正文基准字号，行高拉满（长结论要能连续读） */
.ad-a {
  font-size: var(--fs-md);
  color: var(--text-primary);
  line-height: 1.75;
  word-break: break-word;
}
.ad-a--err {
  color: var(--danger);
  font-size: var(--fs-xs);
  line-height: 1.6;
  white-space: pre-wrap;
}

/* ── Markdown 内的排版（v-html 内容不继承 scoped 属性，必须 :deep）──
   限定在 .ad-md 作用域内，只补必要的几档，避免出现第二套正文样式体系。 */
.ad-md :deep(p) {
  margin: 0 0 var(--sp-2);
}
.ad-md :deep(p:last-child) {
  margin-bottom: 0;
}
.ad-md :deep(ul),
.ad-md :deep(ol) {
  margin: 0 0 var(--sp-2);
  padding-left: 18px;
}
.ad-md :deep(li) {
  margin: 1px 0;
}
.ad-md :deep(strong) {
  font-weight: 600;
}
.ad-md :deep(code) {
  font-family: var(--font-num);
  font-size: 0.92em;
  padding: 1px 4px;
  border-radius: var(--r-sm);
  background: var(--fill);
}
.ad-md :deep(h1),
.ad-md :deep(h2),
.ad-md :deep(h3) {
  margin: var(--sp-3) 0 var(--sp-2);
  font-size: var(--fs-sm);
  font-weight: 600;
  letter-spacing: var(--ls-base);
}
.ad-md :deep(h1:first-child),
.ad-md :deep(h2:first-child),
.ad-md :deep(h3:first-child) {
  margin-top: 0;
}
.ad-md :deep(a) {
  color: inherit;
  text-decoration: underline;
  text-underline-offset: 2px;
}

/* 元信息：等宽数字，弱化到"余光可见" */
.ad-meta {
  margin: var(--sp-2) 0 0;
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: 3px;
  font-size: var(--fs-xs);
  color: var(--text-tertiary);
}
.ad-num {
  font-family: var(--font-num);
  font-variant-numeric: tabular-nums;
}
.ad-dot {
  opacity: 0.6;
}
/* 元信息行做成按钮：整行可点跳轨迹，但视觉上仍是一条说明文字，不能长得像按钮 */
.ad-meta-btn {
  display: inline-flex;
  align-items: center;
  gap: 3px;
  padding: 0;
  border: none;
  background: none;
  color: inherit;
  font: inherit;
  cursor: pointer;
  border-radius: var(--r-sm);
  transition: color var(--m-tap) var(--m-ease-out);
}
.ad-meta-btn:hover {
  color: var(--text-secondary);
  text-decoration: underline;
  text-underline-offset: 2px;
}
/* 未完整作答的原因：单独一行、带强调色，但它不是错误，所以不用 --danger */
.ad-stop {
  margin-left: var(--sp-1);
  padding: 0 6px;
  border-radius: var(--r-sm);
  background: var(--fill);
  color: var(--text-secondary);
}

/* 来源由系统补充：用弱提示色，别抢答案的注意力，但要能和正常状态区分开 */
.ad-cite-hint {
  margin-left: var(--sp-1);
  padding: 0 6px;
  border-radius: var(--r-sm);
  background: var(--fill);
  color: var(--text-tertiary, var(--text-secondary));
  cursor: help;
}

/* 待核数字：用 warning 语义色把它与「来源系统补充」（中性灰）区分开——
   两者严重程度不同，一个只是标注方式，一个是内容可能不对。 */
.ad-unverified-hint {
  background: color-mix(in srgb, var(--warning) 16%, transparent);
  color: color-mix(in srgb, var(--warning) 75%, var(--text-primary));
}

/* 在途提示 */
.ad-running {
  display: flex;
  align-items: center;
  gap: var(--sp-2);
  padding: var(--sp-3) 0 var(--sp-1);
  font-size: var(--fs-xs);
  color: var(--text-tertiary);
}
.ad-running-sec {
  margin-left: auto;
}
/* 旋转圈：用边框 + 旋转而不是动画图标，形状与按钮体系一致 */
.ad-spinner {
  width: 11px;
  height: 11px;
  border-radius: 50%;
  border: 1.5px solid var(--border);
  border-top-color: var(--text-secondary);
  animation: ad-spin 0.7s linear infinite;
  flex-shrink: 0;
}
@keyframes ad-spin {
  to {
    transform: rotate(360deg);
  }
}
/* 尊重"减少动态效果"偏好：旋转本身是唯一的进行中信号，降级为静态点 */
@media (prefers-reduced-motion: reduce) {
  .ad-spinner {
    animation: none;
    border-top-color: var(--text-secondary);
    background: var(--text-tertiary);
  }
}

/* ── 输入区  */
.ad-foot {
  flex-shrink: 0;
  padding: var(--sp-2) var(--sp-3) var(--sp-15);
  border-top: 1px solid var(--border);
}

/* 输入框 + 发送键共处一个凹槽：发送键贴在框内右下，不额外占一行高度 */
.ad-input-wrap {
  position: relative;
  display: flex;
  align-items: flex-end;
  gap: var(--sp-2);
}

.ad-input {
  flex: 1 1 auto;
  min-width: 0;
  resize: none;
  padding: var(--sp-2) var(--sp-10) var(--sp-2) var(--sp-15);
  border: 1px solid var(--border);
  border-radius: var(--r-md);
  background: var(--surface);
  color: var(--text-primary);
  font-family: inherit;
  font-size: var(--fs-xs);
  line-height: 1.6;
  transition: border-color var(--m-tap) var(--m-ease-out);
}
.ad-input::placeholder {
  color: var(--text-tertiary);
}
.ad-input:focus {
  outline: none;
  border-color: var(--panel-border);
}
.ad-input:disabled {
  background: var(--fill);
  cursor: default;
}

/* 发送键：圆形实心，尺寸只够放图标——它是这条抽屉里唯一的主动作 */
.ad-send {
  position: absolute;
  right: 7px;
  bottom: 7px;
  width: 24px;
  height: 24px;
  display: flex;
  align-items: center;
  justify-content: center;
  border: none;
  border-radius: var(--r-pill);
  background: var(--text-primary);
  color: var(--surface);
  cursor: pointer;
  transition: opacity var(--m-tap) var(--m-ease-out);
}
.ad-send:disabled {
  opacity: 0.18;
  cursor: default;
}
.ad-send svg {
  width: 13px;
  height: 13px;
}

.ad-foot-hint {
  margin: var(--sp-1) 0 0;
  display: flex;
  align-items: center;
  gap: 2px;
  font-size: 11px;
  color: var(--text-tertiary);
}
.ad-kbd {
  font-family: var(--font-num);
  font-size: 10px;
  padding: 0 4px;
  border: 1px solid var(--border);
  border-radius: 4px;
  color: var(--text-secondary);
  line-height: 1.5;
}

/* ── 轨迹面
   列表行按"状态 + 问题 + 事实 + 时间"四段排；问题占弹性宽度并截断，
   因为问题原文可能很长，而它是唯一需要读全文的字段——展开后靠 title 兜底。 */
.ad-icon-btn.is-on {
  background: var(--fill);
  color: var(--text-primary);
}

.ad-tr-hint {
  margin: 0;
  padding: var(--sp-2) 0;
  font-size: var(--fs-xs);
  color: var(--text-tertiary);
  line-height: 1.7;
}

.ad-tr-err {
  margin: 0 0 var(--sp-2);
  font-size: var(--fs-xs);
  color: var(--danger-text);
  line-height: 1.6;
}

.ad-tr-list {
  list-style: none;
  margin: 0;
  padding: 0;
  display: flex;
  flex-direction: column;
  gap: 2px;
}

.ad-tr-row {
  width: 100%;
  display: grid;
  /* 状态列定宽：每行是独立的 grid，用 auto 会让「被上限截断」把问题文字顶得
     比「失败」更靠右，扫视时左边界参差。62px 刚好容下最长的四字标签。 */
  grid-template-columns: 62px 1fr auto;
  grid-template-areas:
    'status q time'
    'status facts time';
  align-items: center;
  gap: 1px var(--sp-2);
  padding: 6px var(--sp-2);
  border: none;
  border-radius: var(--r-sm);
  background: none;
  color: inherit;
  text-align: left;
  cursor: pointer;
  transition: background var(--m-tap) var(--m-ease-out);
}
.ad-tr-row:hover {
  background: var(--fill);
}

/* 状态标记：四种终态各一色。running 用 info，被截断用 warning，
   失败用 danger-text —— 颜色只做"扫一眼能分组"，文字仍以 label 为准 */
.ad-tr-status {
  grid-area: status;
  align-self: start;
  /* 定宽列里必须 start，否则标签底色会被拉伸成整列宽 */
  justify-self: start;
  margin-top: 1px;
  padding: 0 5px;
  border-radius: 3px;
  font-size: 10px;
  line-height: 1.6;
  white-space: nowrap;
  background: var(--fill);
  color: var(--text-tertiary);
}
.ad-tr-status.is-answered {
  background: color-mix(in srgb, var(--success) 12%, transparent);
  color: var(--success-text);
}
.ad-tr-status.is-stopped {
  background: color-mix(in srgb, var(--warning) 14%, transparent);
  color: var(--warning-text);
}
.ad-tr-status.is-failed {
  background: var(--danger-fg);
  color: var(--danger-text);
}
.ad-tr-status.is-running {
  background: color-mix(in srgb, var(--info) 12%, transparent);
  color: var(--info-text);
}

.ad-tr-q {
  grid-area: q;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  font-size: var(--fs-sm);
  color: var(--text-primary);
}

.ad-tr-facts {
  grid-area: facts;
  display: flex;
  align-items: center;
  gap: 3px;
  font-size: 11px;
  color: var(--text-tertiary);
}

.ad-tr-time {
  grid-area: time;
  align-self: start;
  margin-top: 2px;
  font-family: var(--font-num);
  font-size: 10px;
  color: var(--text-tertiary);
  white-space: nowrap;
}

/* 展开区：左侧一道竖线把它和列表行分开，避免看起来又是一条记录 */
.ad-tr-detail {
  margin: 2px 0 var(--sp-2) calc(var(--sp-2) + 4px);
  padding: var(--sp-2) 0 var(--sp-1) var(--sp-3);
  border-left: 1px solid var(--border);
}

.ad-steps {
  list-style: none;
  margin: 0;
  padding: 0;
  display: flex;
  flex-direction: column;
  gap: 5px;
}

.ad-step {
  display: grid;
  grid-template-columns: 16px 1fr;
  gap: var(--sp-2);
  align-items: start;
}

.ad-step-no {
  font-family: var(--font-num);
  font-size: 10px;
  color: var(--text-tertiary);
  text-align: right;
  padding-top: 2px;
}

.ad-step-main {
  min-width: 0;
}

.ad-step-head {
  margin: 0;
  display: flex;
  align-items: center;
  gap: 5px;
  flex-wrap: wrap;
}

.ad-step-tool {
  font-family: var(--font-num);
  font-size: 11px;
  padding: 0 4px;
  border-radius: 3px;
  background: var(--fill);
  color: var(--text-secondary);
}

.ad-step-dur {
  font-size: 10px;
  color: var(--text-tertiary);
}

.ad-step-kind {
  font-size: 10px;
  padding: 0 4px;
  border-radius: 3px;
  background: var(--danger-fg);
  color: var(--danger-text);
}

/* 参数原文：单行截断。完整内容在 title 里，点开不是必须的阅读动作。
   字号 11px + secondary 而非 10px + tertiary：10px 的三级灰会把下划线吃掉，
   而 `thesis_id` / `since_days` 这类字段名恰好全靠下划线区分——参数行看不清
   等于这段轨迹白记。line-height 显式给值，避免行盒压掉下划线笔画。 */
.ad-step-args {
  margin: 1px 0 0;
  font-family: var(--font-num);
  font-size: 11px;
  line-height: 1.55;
  color: var(--text-secondary);
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.ad-step.is-fail .ad-step-tool {
  color: var(--danger-text);
}

.ad-tr-id {
  margin: var(--sp-2) 0 0;
  font-family: var(--font-num);
  font-size: 10px;
  color: var(--text-tertiary);
  opacity: 0.75;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

/* ── 待确认面
   卡片不做成"通知条"：通知条让人只想划掉，而这里每一条都要人做判断。
   所以按组给出"该怎么看"的提示，并把依据放在按钮正上方——手指落下之前
   视线必然经过它。 */

/* 角标：贴在图标右上角。尺寸压到 14px，只为"有没有东西"，不承担阅读 */
.ad-icon-btn {
  position: relative;
}

.ad-badge {
  position: absolute;
  top: 1px;
  right: 1px;
  min-width: 14px;
  height: 14px;
  padding: 0 3px;
  border-radius: 7px;
  background: var(--text-primary);
  color: var(--surface);
  font-family: var(--font-num);
  font-size: 9px;
  line-height: 14px;
  text-align: center;
  pointer-events: none;
}

.ad-pr-note {
  margin: 0 0 var(--sp-2);
  padding: var(--sp-1) var(--sp-15);
  border-radius: var(--r-sm);
  background: var(--fill);
  font-size: var(--fs-xs);
  color: var(--text-secondary);
}

.ad-pr-group {
  margin-bottom: var(--sp-3);
}

.ad-pr-group-head {
  margin: 0;
  display: flex;
  align-items: baseline;
  gap: 6px;
  font-size: var(--fs-xs);
  font-weight: 600;
  letter-spacing: var(--ls-base);
  color: var(--text-secondary);
}

/* 反驳组用一道实心竖条标记：它是这份列表里唯一"与人直觉相反"的一组 */
.ad-pr-group-head.is-oppose {
  padding-left: 6px;
  border-left: 2px solid var(--danger-text);
}

.ad-pr-group-hint {
  margin: 2px 0 var(--sp-15);
  font-size: 10px;
  line-height: 1.5;
  color: var(--text-tertiary);
}

.ad-pr-list {
  margin: 0;
  padding: 0;
  list-style: none;
  display: flex;
  flex-direction: column;
  gap: var(--sp-15);
}

.ad-pr-card {
  padding: var(--sp-15);
  border: 1px solid var(--border);
  border-radius: var(--r-sm);
  background: var(--surface);
}

.ad-pr-top {
  display: flex;
  align-items: center;
  gap: 6px;
  flex-wrap: wrap;
}

.ad-pr-entity {
  font-size: var(--fs-xs);
  font-weight: 600;
  color: var(--text-primary);
}

.ad-pr-stance {
  font-size: 10px;
  padding: 0 4px;
  border-radius: 3px;
  background: var(--fill);
  color: var(--text-secondary);
}

.ad-pr-time {
  margin-left: auto;
  font-family: var(--font-num);
  font-size: 10px;
  color: var(--text-tertiary);
}

/* 主句：这是"要不要采纳"的判据本身，字号用正文级，不跟着元信息缩小 */
.ad-pr-main {
  margin: var(--sp-1) 0 0;
  font-size: var(--fs-sm);
  line-height: 1.6;
  color: var(--text-primary);
}

.ad-pr-facts {
  margin: var(--sp-1) 0 0;
  display: flex;
  flex-wrap: wrap;
  gap: 2px var(--sp-2);
  font-size: 10px;
  color: var(--text-tertiary);
}

.ad-pr-facts div {
  display: flex;
  gap: 4px;
}

.ad-pr-facts dt {
  opacity: 0.8;
}

.ad-pr-facts dd {
  margin: 0;
  font-family: var(--font-num);
  color: var(--text-secondary);
}

/* 「新类型」提示：会被写进事件类型表，以后抽取都按它算。
   与普通 facts 同排版但带底色——它是这一条提案里唯一有副作用的部分 */
.ad-pr-newtype {
  margin-left: 6px;
  padding: 0 4px;
  border-radius: var(--r-sm);
  background: var(--fill);
  color: var(--danger-text);
  font-family: var(--font-ui);
}

/* 存为笔记：与轨迹跳转同排，但它是动作不是链接，所以不加下划线 */
.ad-save-note {
  margin-left: var(--sp-2);
  color: var(--text-tertiary);
}

.ad-save-note:hover {
  text-decoration: none;
  color: var(--text-primary);
}

.ad-save-note:disabled {
  cursor: default;
  opacity: 0.6;
}

/* 缺退出条件要在确认前就显出代价：覆盖清单的价值一半在退出，另一半在盯 */
.ad-pr-facts dd.is-warn {
  color: var(--danger-text);
}

.ad-pr-why {
  margin: var(--sp-15) 0 0;
  font-size: 11px;
  line-height: 1.6;
  color: var(--text-secondary);
}

.ad-pr-why-tag {
  margin-right: 4px;
  padding: 0 3px;
  border-radius: 2px;
  background: var(--fill);
  font-size: 10px;
  color: var(--text-tertiary);
}

.ad-pr-actions {
  margin-top: var(--sp-15);
  display: flex;
  align-items: center;
  gap: 6px;
}

.ad-pr-btn {
  padding: 3px 10px;
  font-size: var(--fs-xs);
  border: 1px solid var(--border);
  border-radius: var(--r-sm);
  background: none;
  color: var(--text-secondary);
  cursor: pointer;
  transition:
    background var(--m-tap) var(--m-ease-out),
    color var(--m-tap) var(--m-ease-out);
}

.ad-pr-btn:hover:not(:disabled) {
  background: var(--fill);
  color: var(--text-primary);
}

.ad-pr-btn.is-accept {
  border-color: var(--text-primary);
  color: var(--text-primary);
  font-weight: 600;
}

.ad-pr-btn.is-accept:hover:not(:disabled) {
  background: var(--text-primary);
  color: var(--surface);
}

.ad-pr-btn:disabled {
  opacity: 0.5;
  cursor: default;
}

.ad-pr-trace {
  margin-left: auto;
  padding: 0;
  border: none;
  background: none;
  font-size: 10px;
  color: var(--text-tertiary);
  cursor: pointer;
  text-decoration: underline;
  text-underline-offset: 2px;
}

.ad-pr-trace:hover {
  color: var(--text-secondary);
}

.ad-local {
  margin-top: var(--sp-4);
  padding-top: var(--sp-3);
  border-top: 1px solid var(--border);
}

.ad-local-title {
  margin: 0 0 var(--sp-2);
  font-size: var(--fs-xs);
  font-weight: 600;
  color: var(--text-secondary);
}

.ad-local-list {
  display: flex;
  flex-direction: column;
  gap: var(--sp-2);
  margin: 0;
  padding: 0;
  list-style: none;
}

.ad-local-item {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: var(--sp-2);
  padding: var(--sp-2) var(--sp-3);
  border: 1px solid var(--border);
  border-radius: var(--r-sm);
  background: var(--surface);
}

.ad-local-main {
  display: flex;
  align-items: center;
  gap: var(--sp-2);
  min-width: 0;
}

.ad-local-tag {
  flex: none;
  padding: 1px 6px;
  border-radius: var(--r-sm);
  background: var(--fill);
  font-size: 10px;
  color: var(--text-secondary);
}

.ad-local-path {
  overflow: hidden;
  font-size: var(--fs-xs);
  color: var(--text-primary);
  text-overflow: ellipsis;
  white-space: nowrap;
}

.ad-local-undone {
  flex: none;
  font-size: 10px;
  color: var(--text-tertiary);
}

/* 待确认工具栏：批量审核仅限低风险，高风险必须逐条过 */
.ad-pr-toolbar {
  display: flex;
  flex-direction: column;
  gap: var(--sp-2);
  padding: var(--sp-2) var(--sp-3);
  margin-bottom: var(--sp-3);
  border: 1px solid var(--border);
  border-radius: var(--r-sm);
  background: var(--fill);
}

.ad-pr-toolbar-hint {
  font-size: var(--fs-xs);
  color: var(--text-secondary);
  line-height: 1.5;
}

.ad-pr-toolbar-actions {
  display: flex;
  align-items: center;
  gap: var(--sp-2);
  flex-wrap: wrap;
}

.ad-pr-url {
  word-break: break-all;
}

/* `/` Skill 菜单：贴着输入框上方浮起，实心浮层不叠模糊 */
.ad-slash {
  margin-bottom: var(--sp-2);
  max-height: 196px;
  overflow-y: auto;
  border: 1px solid var(--border);
  border-radius: var(--r-md);
  background: var(--surface);
  box-shadow: var(--shadow-panel);
}
.ad-slash-empty {
  padding: var(--sp-3);
  font-size: var(--fs-xs);
  line-height: 1.6;
  color: var(--text-tertiary);
}
.ad-slash-item {
  display: flex;
  flex-direction: column;
  align-items: flex-start;
  gap: 2px;
  width: 100%;
  padding: var(--sp-2) var(--sp-3);
  border: 0;
  background: transparent;
  text-align: left;
  cursor: pointer;
}
.ad-slash-item + .ad-slash-item {
  border-top: 1px solid var(--border);
}
.ad-slash-item:hover,
.ad-slash-item.is-active {
  background: var(--fill);
}
.ad-slash-name {
  font-size: var(--fs-sm);
  font-weight: 600;
  color: var(--primary-text);
}
.ad-slash-desc {
  font-size: var(--fs-xs);
  line-height: 1.5;
  color: var(--text-tertiary);
}

/* 已选 Skill 胶囊 */
.ad-skill-chip {
  display: inline-flex;
  align-items: center;
  gap: var(--sp-1);
  align-self: flex-start;
  margin-bottom: var(--sp-2);
  padding: 2px var(--sp-2);
  border: 1px solid var(--primary);
  border-radius: var(--r-pill);
  background: var(--primary-tint);
  color: var(--primary-text);
  font-size: var(--fs-xs);
  font-weight: 600;
}
.ad-skill-chip button {
  border: 0;
  background: transparent;
  color: inherit;
  font-size: 14px;
  line-height: 1;
  cursor: pointer;
}
</style>
