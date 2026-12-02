# 产品能力矩阵（CAP）

> **2026-12-02 口径**：本文件是产品能力账（CAP）。§1.1 已拆成“紧凑状态表 + 证据附录”：每条 CAP 的完整证据/缺口见 [`06-cap-evidence.md`](06-cap-evidence.md) 的锚点。CAP 与 144 格设计矩阵是两本账：CAP 回答“产品能力有没有”，设计矩阵回答“机制/数据/校准/回放是否成立”；D 级见 `15-144-grid-audit.csv`、`19-universe-grid-ledger.md`，本表不直接映射 D 级。

> **状态口径**：本表 **107 行**是登记行，不是 107 个唯一 CAP（**105 个唯一 CAP**；重复 CAP 保留各自 Job/状态）。“部分”必须写具体缺口；注册表把某 CAP 记在未交付批次名下时写“未交付”，不能靠“没列出来”暗示。

> **已知空洞（2026-11-16 发现，未关）**：没有一行把“模型管道 + AI 闭环”登记为 JOB-0005 的能力；CAP-019 只是 AI 增强命名。补登或补验收前，该工作不在能力账上。

### 1.1 能力状态总表（2026-12-02）

| CAP | 能力 | Job | 现状 | 证据 |
|---|---|---|---|---|
| CAP-001 | 桌面启动、窗口、日志与错误诊断 | 0001 | 已交付 | [证据](06-cap-evidence.md#cap-001-01) |
| CAP-002 | 类型安全 IPC、事件、命令取消 | 0001 | 部分 | [证据](06-cap-evidence.md#cap-002-01) |
| CAP-003 | 设置、主题、语言、数据目录 | 0001, 0004 | 部分 | [证据](06-cap-evidence.md#cap-003-01) |
| CAP-004 | 多世界/项目目录与切换 | 0004 | 部分 | [证据](06-cap-evidence.md#cap-004-01) |
| CAP-005 | 命名存档、自动保存、导出导入 | 0004, **R30** | 部分 | [证据](06-cap-evidence.md#cap-005-01) |
| CAP-010 | L0–L6 分层世界生成 | 0003 | 部分 | [证据](06-cap-evidence.md#cap-010-01) |
| CAP-011 | 原型、自定义配方、易经推导世界 | 0003, 0010 | 部分 | [证据](06-cap-evidence.md#cap-011-01) |
| CAP-012 | 天体、地质、气候、生物圈、文明、叙事层 | 0003 | 已交付 | [证据](06-cap-evidence.md#cap-012-01) |
| CAP-013 | 物种、食物网、栖息地、智慧种 | 0003 | 部分 | [证据](06-cap-evidence.md#cap-013-01) |
| CAP-014 | 行星/星球/宇宙 seed 派生 | 0003 | 部分 | [证据](06-cap-evidence.md#cap-014-01) |
| CAP-017 | 世界本地历、时区、日长、纪元投影 | 0003 | 已交付 | [证据](06-cap-evidence.md#cap-017-01) |
| CAP-018 | 世界实体实例化与规则集编译 | 0003, 0004, **0095**, **0105**, **0106**, **0113**, **0114**, **0115** | 部分 | [证据](06-cap-evidence.md#cap-018-01) |
| CAP-020 | 固定 tick、系统 stage、提交顺序 | 0002, 0004 | 已交付 | [证据](06-cap-evidence.md#cap-020-01) |
| CAP-021 | 世界事件总线、事件契约、sink | 0004 | 已交付 | [证据](06-cap-evidence.md#cap-021-01) |
| CAP-022 | 编年史、时间线、世界记忆投影 | 0004, 0009 | 部分 | [证据](06-cap-evidence.md#cap-022-01) |
| CAP-024 | 阶段导演、氛围、困境逻辑、命运锚点 | 0009, **0044**, **0060**, **0061** | 部分 | [证据](06-cap-evidence.md#cap-024-01) |
| CAP-025 | 题材注册、模块清单、引擎耦合审计 | 0002, 0004 | 部分 | [证据](06-cap-evidence.md#cap-025-01) |
| CAP-026 | 世界生命周期与运行状态机 | 0004 | 部分 | [证据](06-cap-evidence.md#cap-026-01) |
| CAP-027 | 系统性能画像与 cadence 成本 | 0004 | 部分 | [证据](06-cap-evidence.md#cap-027-01) |
| CAP-014 | 行星/星球/宇宙 seed 派生 | 0006 | 部分 | [证据](06-cap-evidence.md#cap-014-02) |
| CAP-015 | Planet LOD、焦点缓存、非焦点聚合 | 0006 | 部分 | [证据](06-cap-evidence.md#cap-015-01) |
| CAP-016 | 星图、聚焦、切换、宇宙索引 UI | 0006 | 部分 | [证据](06-cap-evidence.md#cap-016-01) |
| CAP-040 | 资源流、库存、生产、工坊 | 0007, **0094**, **0095**, **0097**, **0100**, **0102** | 部分 | [证据](06-cap-evidence.md#cap-040-01) |
| CAP-041 | 农业、收成、饥荒 | 0007, **0102**, **0103** | 部分 | [证据](06-cap-evidence.md#cap-041-01) |
| CAP-042 | 市场、供需、价格、消费 | 0007, **0094**, **0095**, **0099** | 部分 | [证据](06-cap-evidence.md#cap-042-01) |
| CAP-043 | 税收、财政、经济周期 | 0007 | 部分 | [证据](06-cap-evidence.md#cap-043-01) |
| CAP-023 | 跨尺度投影、世界尺度、资源账本 | 0007 | 部分 | [证据](06-cap-evidence.md#cap-023-01) |
| CAP-050 | 人口动态、聚合人口、承载容量 | 0008, **0101**, **R12**, **R16**, **R17**, **R18**, **R19**, **R20**, **R23**, **R24**, **R25** | 部分 | [证据](06-cap-evidence.md#cap-050-01) |
| CAP-051 | 派系、势力强度、继承、家族谱系 | 0008, **0069** | 部分 | [证据](06-cap-evidence.md#cap-051-01) |
| CAP-057 | 社会发展路径、文明阶段 | 0008, **0072** | 部分 | [证据](06-cap-evidence.md#cap-057-01) |
| CAP-062 | 科技、发明、传播、学术、编译 | 0008, **0065** | 部分 | [证据](06-cap-evidence.md#cap-062-01) |
| CAP-007 | 世界树、平行世界/人生分叉、世界差异 | 0004/0006 | **未交付** | [证据](06-cap-evidence.md#cap-007-01) |
| CAP-019 | 世界名称/物种描述等 AI 增强 | 0005/0006 | **未交付** | [证据](06-cap-evidence.md#cap-019-01) |
| CAP-044 | 商业公会、贸易、运输、货币通胀 | 0007/0008/**0014**, **0055**, **0057**, **0064**, **0066**, **0069**, **0071**, **0077**, **0080**, **0091**, **0104**, **0108**, **0111**, **0112** | 部分 | [证据](06-cap-evidence.md#cap-044-01) |
| CAP-045 | 节庆经济效果 | 0007/0008 | **未交付** | [证据](06-cap-evidence.md#cap-045-01) |
| CAP-046 | 蒸汽机械与产业跃迁 | 0008, **0045**, **0060**, **0061** | 部分 | [证据](06-cap-evidence.md#cap-046-01) |
| CAP-048 | 聚落实体：场所、物资、个体、器物履历 | 0007, **0096**, **0097**, **0100**, **0102**, **0103**, **0104**, **0107**, **0109**, **0110**, **0116**, **0117**, **0118**, **0119** | 部分 | [证据](06-cap-evidence.md#cap-048-01) |
| CAP-013 | 物种、食物网、栖息地、智慧种（生态侧） | 0003/0007 | 部分 | [证据](06-cap-evidence.md#cap-013-02) |
| CAP-078 | 日常编年、日志、聊天、群聊、Copilot | 0011, **0033** | 部分 | [证据](06-cap-evidence.md#cap-078-01) |
| CAP-080 | 成长记录与训练数据收集 | 0012, **0034**, **0063**, **0067**, **0070**, **0075**, **0079** | 部分 | [证据](06-cap-evidence.md#cap-080-01) |
| CAP-098 | AI 世界生成工具：schema 提案、预览、确认后创建 | 0003, 0011 | 未交付 | [证据](06-cap-evidence.md#cap-098-01) |
| CAP-114 | 系统资源、服务状态、日志、诊断 | 0001, 0013 | 部分 | [证据](06-cap-evidence.md#cap-114-01) |
| CAP-115 | 遥测/指标、trace 关联、错误面板 | 0005, 0013, **0055**, **0057** | 部分 | [证据](06-cap-evidence.md#cap-115-01) |
| CAP-101 | 规划、计划执行、编排、专家/团队 | 0011 | 部分 | [证据](06-cap-evidence.md#cap-101-01) |
| CAP-102 | 技能加载、worker、工具注册 | 0011 | 部分 | [证据](06-cap-evidence.md#cap-102-01) |
| CAP-103 | MCP client/launcher | 0011, **0022** | 部分 | [证据](06-cap-evidence.md#cap-103-01) |
| CAP-104 | 审批、ACL、预算、不可信输入隔离 | 0011 | 部分 | [证据](06-cap-evidence.md#cap-104-01) |
| CAP-106 | 关系型/向量记忆、用户画像 | 0011 | 部分 | [证据](06-cap-evidence.md#cap-106-01) |
| CAP-073 | 八字、紫微、西占、神煞、合婚、三元 | 0010, **R18** | 部分 | [证据](06-cap-evidence.md#cap-073-01) |
| CAP-105 | Trace、指标、历史、反思、自改进 | 0011 | 部分 | [证据](06-cap-evidence.md#cap-105-01) |
| CAP-074 | 易经起卦、世界卦、卦象映射 | 0010 | 部分 | [证据](06-cap-evidence.md#cap-074-01) |
| CAP-079 | 角色卡/世界卡、创建、导入、导出 | 0009, 0013, **0021, 0027, 0052**, **0062**, **0070** | 部分 | [证据](06-cap-evidence.md#cap-079-01) |
| CAP-093 | 资产/文件/世界卡导入导出 | 0013 | 部分 | [证据](06-cap-evidence.md#cap-093-01) |
| CAP-094 | Web/GitHub 工具与外部研究 | 0011 | 部分 | [证据](06-cap-evidence.md#cap-094-01) |
| CAP-095 | 插件和脚本能力 | 0011 | 部分 | [证据](06-cap-evidence.md#cap-095-01) |
| CAP-096 | 图像/TTS 生成、角色立绘、场景背景与资产 URL | 0011, **0076** | 部分 | [证据](06-cap-evidence.md#cap-096-01) |
| CAP-097 | 命盘/报告/世界摘要导出 | 0010, 0013, **0020** | 部分 | [证据](06-cap-evidence.md#cap-097-01) |
| CAP-110 | 模型扫描、选择、切换、卸载、健康 | 0005, 0012, **0060** | 部分 | [证据](06-cap-evidence.md#cap-110-01) |
| CAP-111 | 模型下载、校验、更新 | 0012, 0016, **0024**, **0055** | 部分 | [证据](06-cap-evidence.md#cap-111-01) |
| CAP-056 | Being 自主行动、需求、晋升活跃集 | 0009, **0091**, **0092** | 部分 | [证据](06-cap-evidence.md#cap-056-01) |
| CAP-075 | 命运弧、天道、抉择、人生剧情 | 0009 | 部分 | [证据](06-cap-evidence.md#cap-075-01) |
| CAP-076 | 事件提案、律法提案、世界叙事 | 0009, **0025** | 部分 | [证据](06-cap-evidence.md#cap-076-01) |
| CAP-077 | Being 脑、记忆、知识、信念、情绪、目标、关系 | 0009 | 部分 | [证据](06-cap-evidence.md#cap-077-01) |
| CAP-030 | 地质、地形、地理、领土 | 0018, **R28** | 部分 | [证据](06-cap-evidence.md#cap-030-01) |
| CAP-031 | 气候、天气、环境退化 | 0018, **R11b/R11c1/R11c2/R11c3** | 部分 | [证据](06-cap-evidence.md#cap-031-01) |
| CAP-032 | 生态系统：生物量、植物、能量、养分、个体、出生 | 0018 | 部分 | [证据](06-cap-evidence.md#cap-032-01) |
| CAP-033 | 捕食、兽群、生物行为、受伤 | 0018 | 部分 | [证据](06-cap-evidence.md#cap-033-01) |
| CAP-034 | 灾害、灾变、瘟疫 | 0018 | 部分 | [证据](06-cap-evidence.md#cap-034-01) |
| CAP-035 | 种族生态、迁徙、混血、文明等级 | 0018, **0092**, **0093** | 部分 | [证据](06-cap-evidence.md#cap-035-01) |
| CAP-036 | 生态资源同步与动物个体观察 | 0018, **0080** | 部分 | [证据](06-cap-evidence.md#cap-036-01) |
| CAP-052 | 法律、犯罪、监禁、执法 | 0009, **0026** | 部分 | [证据](06-cap-evidence.md#cap-052-01) |
| CAP-054 | 信息传播、谣言、影响力 | 0008, **0026** | 部分 | [证据](06-cap-evidence.md#cap-054-01) |
| CAP-053 | 教育、心理、死亡级联、医疗 | 0008, **0032** | 部分 | [证据](06-cap-evidence.md#cap-053-01) |
| CAP-055 | 地下社会、秘密组织、奴隶劳动 | 0008, **0032** | 部分 | [证据](06-cap-evidence.md#cap-055-01) |
| CAP-058 | Agent 社会发展引擎 | 0009, **0046** | 部分 | [证据](06-cap-evidence.md#cap-058-01) |
| CAP-060 | 文化、艺术、娱乐、建筑、节日 | 0008, **0032** | 部分 | [证据](06-cap-evidence.md#cap-060-01) |
| CAP-061 | 宗教、教派、神化、Dharma 终结 | 0008, **0036** | 部分 | [证据](06-cap-evidence.md#cap-061-01) |
| CAP-063 | 语言、文字、习俗、禁忌 | 0008, **0036** | 部分 | [证据](06-cap-evidence.md#cap-063-01) |
| CAP-064 | 体育竞赛、英雄、传奇 | 0008, **0036** | 部分 | [证据](06-cap-evidence.md#cap-064-01) |
| CAP-065 | 官僚、考试、任免、派系 | 0008, **0041**, **0060**, **0061** | 部分 | [证据](06-cap-evidence.md#cap-065-01) |
| CAP-066 | 外交、使节、联姻、条约 | 0008, **0041**, **0060**, **0061** | 部分 | [证据](06-cap-evidence.md#cap-066-01) |
| CAP-067 | 王朝周期、内战、政体变化 | 0008, **0041**, **0060**, **0061** | 部分 | [证据](06-cap-evidence.md#cap-067-01) |
| CAP-068 | 战争、战役、围攻、军备、军衔 | 0008, **0042**, **0060**, **0061** | 部分 | [证据](06-cap-evidence.md#cap-068-01) |
| CAP-069 | 探险、任务、航海、星际 | 0008, **0043**, **0060**, **0061** | 部分 | [证据](06-cap-evidence.md#cap-069-01) |
| CAP-070 | 修真、境界、功法、宗门、天劫 | 0010, **0035** | 部分 | [证据](06-cap-evidence.md#cap-070-01) |
| CAP-071 | 武术、医药炼丹、预言占卜、因果轮回 | 0010, **0035** | 部分 | [证据](06-cap-evidence.md#cap-071-01) |
| CAP-072 | 天谴、历史神化、星象历法 | 0010, **0035** | 部分 | [证据](06-cap-evidence.md#cap-072-01) |
| CAP-090 | 小说/文本/共享资料导入 | 0011, **0028** | 部分 | [证据](06-cap-evidence.md#cap-090-01) |
| CAP-092 | 内容生成、连续性检查、研究、前端工具 | 0011, **0028** | 部分 | [证据](06-cap-evidence.md#cap-092-01) |
| CAP-100 | 会话、消息、流式聊天 | 0011, **0028** | 部分 | [证据](06-cap-evidence.md#cap-100-01) |
| CAP-091 | 剧本/情节/场景/角色编辑生成 | 0011, **0031** | 部分 | [证据](06-cap-evidence.md#cap-091-01) |
| CAP-107 | 前端 Agent 页面、运行面板、审批 | 0011, **0037, 0039**, **0061**, **0067**, **0074** | 部分 | [证据](06-cap-evidence.md#cap-107-01) |
| CAP-119 | 运行时能力、工具、Agent、技能清单 | 0011, **0037, 0039**, **0074** | 部分 | [证据](06-cap-evidence.md#cap-119-01) |
| CAP-120 | 先天身份：出生时刻、性别、父母、祖德、四柱八字 | **R19**, **R20**, **R21**, **R27** | 部分 | [证据](06-cap-evidence.md#cap-120-01) |
| CAP-121 | 出生户/户实体：出生户号、成员表与同户存活人数 | **R22**, **R26**, **R27** | 部分 | [证据](06-cap-evidence.md#cap-121-01) |
| CAP-122 | 玩家命令与交互闭环：市场税率、国库拨款、人物指令 | **R31** | 部分 | [证据](06-cap-evidence.md#cap-122-01) |
| CAP-123 | 跨子流域调水：缺口画像、路上损失、储备与账本闭合 | **R46** | 部分 | [证据](06-cap-evidence.md#cap-123-01) |
| CAP-124 | 文明法：婚姻与继承制度的可配置字段、越界拒绝与改动事实 | **R47** | 部分 | [证据](06-cap-evidence.md#cap-124-01) |
| CAP-125 | 土壤质地与侵蚀率：15 档气候的质地、可蚀性与肥力，及耕地单产折减 | **R48** | 部分 | [证据](06-cap-evidence.md#cap-125-01) |
| CAP-126 | 种群年龄结构与生态演替：三龄级（幼/成/老）、只有成体繁殖、演替成熟度乘承载能力 | **R49** | 部分 | [证据](06-cap-evidence.md#cap-126-01) |
| CAP-127 | 内容包格式版本、能力清单与规则集编译：manifest 声明、1→2 迁移、严格冲突检测 | **R50** | 部分 | [证据](06-cap-evidence.md#cap-127-01) |
| CAP-128 | 政治 v1：合法性、税收遵从与财政危机 | **R51** | 部分 | [证据](06-cap-evidence.md#cap-128-01) |
| CAP-129 | 舆论与信息失真 v1：逐区域信任/传言/失真、审查命令与信任→合法性反馈 | **R52** | 部分 | [证据](06-cap-evidence.md#cap-129-01) |
| CAP-112 | LoRA/全量训练、进度、取消、评估 | 0012, **0038**, **0060** | 部分 | [证据](06-cap-evidence.md#cap-112-01) |
| CAP-116 | 安装、便携包、升级、回滚 | 0013, **0049, 0050, 0051** | 部分 | [证据](06-cap-evidence.md#cap-116-01) |
| CAP-117 | 通知/邮件等外围通道 | 0011 | 未交付 | [证据](06-cap-evidence.md#cap-117-01) |
| CAP-118 | 用户满意度反馈与统计 | 0011, **0033** | 部分 | [证据](06-cap-evidence.md#cap-118-01) |

## 2. 基础与桌面

| CAP | 能力 | 旧代码证据 | 新归属 | Job | 最小验收 |
|---|---|---|---|---|---|
| CAP-001 | 桌面启动、窗口、日志与错误诊断 | `apps/desktop/src-electron/main.js` | studio-host/app-api | 0001 | 冷启动、命令往返、崩溃日志 |
| CAP-002 | 类型安全 IPC、事件、命令取消 | `apps/desktop/src/api/electron/*`、`src-electron/ipc/*` | app-api/contracts | 0001 | 生成契约无 diff，取消有终态 |
| CAP-003 | 设置、主题、语言、数据目录 | `pages/settings`、`shared/stores/shellPrefsStore.ts` | studio-ui/app-api | 0001/0004 | 重启保持，非法路径拒绝 |
| CAP-004 | 多世界/项目目录与切换 | `features/projects/*`、`worldHandlers.js` | app-api/world-store | 0004 | 切换不串档，失败留在原世界 |
| CAP-005 | 命名存档、自动保存、导出导入 | `src-electron/ipc/saveHandlers.js`、`saveSlices.ts` | world-store/app-api | 0004 | 各故障点恢复、提交后才成功 |
| CAP-007 | 世界树、平行世界/人生分叉、世界差异 | `data/worldFork.ts`、`god-view/agents/worldDiff.ts`、`WorldForkPanel.tsx` | world-store/app-api/studio-ui | 原计划 0004/0006，**均已收口但未做，需重指派** | 分支种子可复现、父节点不串写、diff 正确 |

## 3. 世界与宇宙生成

| CAP | 能力 | 旧代码证据 | 新归属 | Job | 最小验收 |
|---|---|---|---|---|---|
| CAP-010 | L0–L6 分层世界生成 | `packages/fate-core/src/world/virtual/VirtualWorldEngine.ts` | world-gen | 0003 | 每层 golden、同 seed 一致 |
| CAP-011 | 原型、自定义配方、易经推导世界 | `worldRecipe.ts`、`trigramWorldTable.ts` | world-gen | 0003（原型/自定义配方）；0010（易经推导，未实现） | 配置边界、无文明/极端世界 |
| CAP-012 | 天体、地质、气候、生物圈、文明、叙事层 | `virtual/{Celestial,Geology,Climate,Biosphere,Civilization,Narrative}Layer.ts` | world-gen | 0003 | 层间引用与回填不变量 |
| CAP-013 | 物种、食物网、栖息地、智慧种 | `BiosphereLayer.ts`、`lifeForm.ts` | world-gen | 0003 | 食物网无非法取食（**构造性**：捕食者只在同区已有合法猎物时放入）、物种 golden |
| CAP-014 | 行星/星球/宇宙 seed 派生 | `world/universe/seeds.ts` | world-gen | 0003 | 顺序/并行派生一致 |
| CAP-015 | Planet LOD、焦点缓存、非焦点聚合 | `world/universe/{planetLod,bulk,timeSync}.ts` | world-gen/world-sim | 0006 | 非焦点不全量实例化，LOD 边界 |
| CAP-016 | 星图、聚焦、切换、宇宙索引 UI | `features/universe/*`、`pages/cosmic` | studio-ui/world-sim | 0006 | 10 万星投影、切换不在 tick 中 |
| CAP-017 | 世界本地历、时区、日长、纪元投影 | `worldClock.ts`、`universe/timeSync.ts` | world-domain | 0003 | 边界往返、非法日期拒绝 |
| CAP-018 | 世界实体实例化与规则集编译 | `data/initialWorld.ts`、`worldInstantiator.ts` | world-gen/world-sim | 0003/0004 | 生成到 active state 可回放 |
| CAP-019 | 世界名称/物种描述等 AI 增强 | `speciesFlavorClient.ts`、`worldInstantiator` 相关 | world-ai | 原计划 0005/0006，**0005 收口未做、0006 已收口，需重指派** | 离线保留本地名，接受结果固化 |

## 4. 模拟核心与跨域机制

| CAP | 能力 | 旧代码证据 | 新归属 | Job | 最小验收 |
|---|---|---|---|---|---|
| CAP-020 | 固定 tick、系统 stage、提交顺序 | `SimulationOrchestrator.ts`、`engineClock.ts` | world-sim | 0002/0004 | 多速度同 hash、backpressure |
| CAP-021 | 世界事件总线、事件契约、sink | `engines/core/{WorldEventBus,eventContract,worldEventSinkService}.ts` | world-sim | 0004 | 同 tick sequence 唯一、消费者不改事实 |
| CAP-022 | 编年史、时间线、世界记忆投影 | `ChronicleArchiver.ts`、`worldTimeline.ts`、`worldMemoryProjector.ts` | world-sim/app-api | 0004/0009 | 可从快照重建，分页稳定 |
| CAP-023 | 跨尺度投影、世界尺度、资源账本 | `crossScaleProjector.ts`、`worldScales.ts`、`resourceStockLedger.ts` | world-domain/world-sim | 0006/0007 | 守恒、重复投影幂等 |
| CAP-024 | 阶段导演、氛围、困境逻辑、命运锚点 | `StageDirectorEngine.ts`、`stageMoodLogic.ts`、`dilemmaLogic.ts`、`fateAnchorService.ts` | world-sim/world-ai | 0009, **0044** | 候选确定、AI 提议过期/接受 |
| CAP-025 | 题材注册、模块清单、引擎耦合审计 | `engineGenreRegistry.ts`、`moduleManifest.ts`、`engineCouplingAudit.ts` | world-domain/tools | 0002/0004 | 规则包编译、越界依赖检查 |
| CAP-026 | 世界生命周期与运行状态机 | `worldLifecycle.ts`、GodView 调用链 | app-api | 0004 | UI 关闭不隐式销毁，状态可恢复 |
| CAP-027 | 系统性能画像与 cadence 成本 | `engineTickProfiler.ts`、`engineCadence.ts` | world-sim/tools | 0004 | 逐系统耗时、地板与空转反证 |

## 5. 自然与生态

| CAP | 能力 | 旧代码证据 | 新归属 | Job | 最小验收 |
|---|---|---|---|---|---|
| CAP-030 | 地质、地形、地理、领土 | `nature/{GeologyTerrain,GeographyTerritory}Engine.ts` | world-sim | 0007 | 区域邻接/资源边界不变量 |
| CAP-031 | 气候、天气、环境退化 | `nature/{Climate,Weather,Environment}Engine.ts` | world-sim | 0007 | 季节周期、极端值、退化恢复 |
| CAP-032 | 生态系统：生物量、植物、能量、养分、个体、出生 | `nature/Ecology*.ts` | world-sim | 0007 | 单位统一、守恒、个体不反写种群真源 |
| CAP-033 | 捕食、兽群、生物行为、受伤 | `CreatureAgentEngine.ts`、`shared/domain/creatureBehavior.ts` | world-sim | 0007 | 栖息地门控、需求/肠道状态 |
| CAP-034 | 灾害、灾变、瘟疫 | `DisasterEngine.ts`、`EcologyCatastrophe.ts`、`PlagueEngine.ts` | world-sim | 0007 | 生命周期与恢复、重复触发幂等 |
| CAP-035 | 种族生态、迁徙、混血、文明等级 | `RaceEcologyEngine.ts` | world-sim | 0008 | 迁移/混血记录可追溯 |
| CAP-036 | 生态资源同步与动物个体观察 | `EcologyResourceSync.ts`、`EcologyIndividuals.ts`、兽卡 UI | world-sim/app-api | 0007 | 资源同步不双计、卡片读模型 |

## 6. 经济

| CAP | 能力 | 旧代码证据 | 新归属 | Job | 最小验收 |
|---|---|---|---|---|---|
| CAP-040 | 资源流、库存、生产、工坊 | `economy/{ResourceFlow,CraftManufacturing}Engine.ts` | world-sim | 0007 | 资源守恒、容量/损耗规则 |
| CAP-041 | 农业、收成、饥荒 | `economy/AgricultureEngine.ts` | world-sim | 0007 | 季节/灾害耦合、区域独立 |
| CAP-042 | 市场、供需、价格、消费 | `economy/{Market,Consumption}Engine.ts` | world-sim | 0007 | 非负价格、需求变化可解释 |
| CAP-043 | 税收、财政、经济周期 | `economy/{Tax,Economy}Engine.ts` | world-sim | 0007 | 收支闭合、重复 tick 防护 |
| CAP-044 | 商业公会、贸易、运输、货币通胀 | `economy/{CommerceGuild,Transportation,CurrencyInflation}Engine.ts` | world-sim | 0007/0008 | 路线/成员引用完整，通胀边界 |
| CAP-045 | 节庆经济效果 | `economy/FestivalEffectService.ts` | world-sim | 0007/0008 | 多增益互不覆盖，衰减正确 |
| CAP-046 | 蒸汽机械与产业跃迁 | `SteamMachineryEngine.ts` | world-sim | 0008, **0045** | 科技门槛、资源约束 |
| CAP-048 | 聚落实体：场所、物资、个体、器物履历 | `god-view/settlement/settlementModel.ts`、`settlementStore.ts`、`settlementLink.ts` | world-sim/world-store | 原计划 0007，**第一批切片未做（只有 `Location` 与市场账本），需重指派** | 场所/物品引用完整，微观汇总回大世界不双计 |

## 7. 社会、人口、法律与地下

| CAP | 能力 | 旧代码证据 | 新归属 | Job | 最小验收 |
|---|---|---|---|---|---|
| CAP-050 | 人口动态、聚合人口、承载容量 | `PopulationDynamicsEngine.ts`、`aggregateEngine.ts`、`regionPopulationStore.ts` | world-sim | 0008/**R12** | 总量/年龄结构守恒 |
| CAP-051 | 派系、势力强度、继承、家族谱系 | `FactionEngine.ts`、`factionStrength.ts`、`SuccessionEngine.ts`、`FamilyLineageEngine.ts` | world-sim | 0008 | 关系无悬空、继承唯一 |
| CAP-052 | 法律、犯罪、监禁、执法 | `LawEngine.ts`、`lawEnforcement.ts`、`lawVerdictService.ts` | world-sim/world-ai | 0009/0026 | 本地裁决可用，AI 复核不重复处罚 |
| CAP-053 | 教育、心理、死亡级联、医疗 | `life/{Education,Psychology,DeathCascade,Medical}Engine.ts` | world-sim | 0008/0009/**0032** | 生命周期单调、医疗记录可追溯 |
| CAP-054 | 信息传播、谣言、影响力 | `society/{Information,BeingInfluence}Engine.ts` | world-sim | 0008/0026 | 传播路径有界、重复不刷屏 |
| CAP-055 | 地下社会、秘密组织、奴隶劳动 | `underworld/{Underworld,SecretSociety,SlaveryLabor}Engine.ts` | world-sim | 0008/**0032** | 身份/自由状态转换合法 |
| CAP-056 | Being 自主行动、需求、晋升活跃集 | `beingAutonomousEngine.ts`、`agentModel.ts`、`promotionEngine.ts` | world-sim/world-ai | 0009 | 每拍每人决策确定、离线可动 |
| CAP-057 | 社会发展路径、文明阶段 | `society/developmentPaths.ts`、`CivilizationStage` | world-domain/world-sim | 0008 | 阶段跃迁门槛与不可逆规则 |
| CAP-058 | Agent 社会发展引擎 | `society/AgentEngine.ts`、`agents/agentModel.ts` | world-sim | 0009, **0046** | agent 决策不越过世界规则 |

## 8. 文化、科技、政治、军事与探索

| CAP | 能力 | 旧代码证据 | 新归属 | Job | 最小验收 |
|---|---|---|---|---|---|
| CAP-060 | 文化、艺术、娱乐、建筑、节日 | `culture/{Culture,ArtEntertainment,Construction,Festival}Engine.ts` | world-sim | 0008/**0032** | 作品/建筑生命周期与引用 |
| CAP-061 | 宗教、教派、神化、 Dharma 终结 | `ReligionEngine.ts`、相关宗教状态 | world-sim | 0008 | 教派冲突不重复、信仰状态可追溯 |
| CAP-062 | 科技、发明、传播、学术、编译 | `culture/{Tech,Academy}Engine.ts` | world-sim | 0008 | 发现门槛、传播前置、版本化作品 |
| CAP-063 | 语言、文字、习俗、禁忌 | `culture/{LanguageScript,Customs}Engine.ts` | world-sim | 0008 | 区域/族群映射完整、违反事件有界 |
| CAP-064 | 体育竞赛、英雄、传奇 | `culture/SportsCompetitionEngine.ts`、`military/HeroEngine.ts` | world-sim | 0008 | 赛果确定、英雄状态与死亡一致 |
| CAP-065 | 官僚、考试、任免、派系 | `politics/BureaucracyEngine.ts` | world-sim | 0008, **0041** | 职位唯一、任期/贪腐边界 |
| CAP-066 | 外交、使节、联姻、条约 | `politics/DiplomacyEngine.ts`、Succession 联姻 | world-sim | 0008, **0041** | 关系对称/互惠规则 |
| CAP-067 | 王朝周期、内战、政体变化 | `politics/{DynastyCycle}Engine.ts` | world-sim | 0008, **0041** | 政权转移不遗留悬空 |
| CAP-068 | 战争、战役、围攻、军备、军衔 | `military/{War,MilitaryDetail}Engine.ts` | world-sim | 0008, **0042** | 战争生命周期、伤亡守恒 |
| CAP-069 | 探险、任务、航海、星际 | `exploration/{AdventureExploration,QuestMission,MaritimeNavigation,Interstellar}Engine.ts` | world-sim | 0008, **0043** | 路线可达、任务状态机、发现唯一 |

## 9. 神秘体系、命理与个体叙事

| CAP | 能力 | 旧代码证据 | 新归属 | Job | 最小验收 |
|---|---|---|---|---|---|
| CAP-070 | 修真、境界、功法、宗门、天劫 | `mystic/CultivationSystemEngine.ts`、`powerSystem*` | world-sim/fate-engine | 0008/0010/**0035** | 境界单调、突破代价上限 |
| CAP-071 | 武术、医药炼丹、预言占卜、因果轮回 | `mystic/{MartialArts,MedicineAlchemy,ProphecyDivination,ReincarnationKarma}Engine.ts` | world-sim/fate-engine | 0008/0010/**0035** | 消耗/收益守恒、预言不篡改历史 |
| CAP-072 | 天谴、历史神化、星象历法 | `mystic/{DivineBacklash,HistoricalDistortion,AstrologyCalendar}Engine.ts` | world-sim/fate-engine | 0008/0010/**0035** | 触发冷却、历史事实不可静默改写 |
| CAP-073 | 八字、紫微、西占、神煞、合婚、三元 | `packages/fate-core/src/{bazi,sanyuan,shenshaSemantics,typesWestern}.ts`、`FateEngine.ts` | fate-engine | 0010 | 权威历表向量、边界/时区/闰月 |
| CAP-074 | 易经起卦、世界卦、卦象映射 | `world/yijing/*`、`trigramWorldTable.ts` | fate-engine/world-gen | 0010 | 同输入确定、映射 schema |
| CAP-075 | 命运弧、天道、抉择、人生剧情 | `baziPlotService.ts`、`tiandaoService.ts`、`lifePlotService.ts`、`pivotEngine.ts` | world-ai/world-sim | 0009 | AI 只提议，过期/重复可拒绝 |
| CAP-076 | 事件提案、律法提案、世界叙事 | `eventProposalService.ts`、`lawEngine.ts`、`NarrativeLayer.ts` | world-ai/world-sim | 0009 | 结构化 schema、接受后固化 |
| CAP-077 | Being 脑、记忆、知识、信念、情绪、目标、关系 | `being/engine/core/*`、`beingBrainStore` 域 | world-ai/world-sim | 0009 | 容量/遗忘/检索/引用不悬空 |
| CAP-078 | 日常编年、日志、聊天、群聊、Copilot | `dailyChronicleService.ts`、`features/chat`、`features/group`、`features/copilot` | world-ai/agent-runtime/studio | 0009/0011 | 上下文一致、离线兜底、无越权工具 |
| CAP-079 | 角色卡/世界卡、创建、导入、导出 | `features/cards`、`characterCardStore.ts`、`worldCardStore.ts` | app-api/studio | 0009/0013 | schema 版本、资源引用、导出可重导入 |
| CAP-080 | 成长记录与训练数据收集 | `features/being-growth/*`、`TrainingDataCollector.ts` | services/training/app-api | 0012 | 导出脱敏、样本来源可追溯 |

## 10. 文本/资产导入与内容生成

| CAP | 能力 | 旧代码证据 | 新归属 | Job | 最小验收 |
|---|---|---|---|---|---|
| CAP-090 | 小说/文本/共享资料导入 | `agents/workers/*Importer.ts`、`pages/import` | agent-runtime/studio | 0011 | 大文件、编码、恶意内容、部分失败 |
| CAP-091 | 剧本/情节/场景/角色编辑生成 | `plotWriter.ts`、`sceneDesigner.ts`、`beingEditor.ts`、`skills/sceneComposer` | agent-runtime/world-ai | 0011 | schema 输出、审批、可回滚 |
| CAP-092 | 内容生成、连续性检查、研究、前端工具 | `skills/{content_generation,continuityCheck,researchAssistant,frontendTools}` | agent-runtime | 0011 | 工具权限、来源标注、坏输出 |
| CAP-093 | 资产/文件/世界卡导入导出 | `assets` router、`fileHandlers.js`、`features/cards` | app-api/studio | 0013 | 路径越界拒绝、资源完整性 |
| CAP-094 | Web/GitHub 工具与外部研究 | `skills/{webSearch,githubTools}` | agent-runtime | 0011 | 网络默认拒绝、allowlist、审计 |
| CAP-095 | 插件和脚本能力 | `features/plugins`、`features/script` | agent-runtime/tools | 0011 | 插件 manifest、权限、隔离 |
| CAP-096 | 图像/TTS 生成、角色立绘、场景背景与资产 URL | `features/copilot/tools/imageGen.ts`、`shared/services/assetGeneration.ts`、`assets` router | app-api/agent-runtime | 0011 | 密钥安全、超时/失败、资产路径、离线提示 |
| CAP-097 | 命盘/报告/世界摘要导出 | `FateReportExport.ts`、`engineWorldSummary.ts`、导出 IPC | app-api/studio | 0010/0013 | 内容完整、可重导入/可打印、无敏感泄漏 |
| CAP-098 | AI 世界生成工具：schema 提案、预览、确认后创建 | `features/copilot/tools/worldGen.ts`、WorldEditor 生成流程、worldFork `origin=ai` | agent-runtime/world-gen/app-api | 0003/0011 | 坏 schema 拒绝、预览不覆盖、seed/来源可追溯 |

## 11. Agent Runtime 与对话

| CAP | 能力 | 旧代码证据 | 新归属 | Job | 最小验收 |
|---|---|---|---|---|---|
| CAP-100 | 会话、消息、流式聊天 | `api/routers/{sessions,streaming,being_chat}`、`core/sessionManager.ts` | agent-runtime/app-api | 0011 | 重连、取消、断流恢复 |
| CAP-101 | 规划、计划执行、编排、专家/团队 | `core/{planner,planRunner,orchestrator,expertRunner,crew,experts,workflowEngine}.ts` | agent-runtime | 0011 | 计划失败/重试/预算/重复执行 |
| CAP-102 | 技能加载、worker、工具注册 | `skills/*`、`agents/workers/*`、`core/tools.ts`、`native_tools.ts` | agent-runtime | 0011 | 未授权工具拒绝、schema 校验 |
| CAP-103 | MCP client/launcher | `mcp/*`、`api/routers/mcp.ts` | agent-runtime | 0011 | 进程隔离、超时、崩溃、权限 |
| CAP-104 | 审批、ACL、预算、不可信输入隔离 | `security/{approvals,acl,budget,untrusted,sandbox}.ts` | agent-runtime | 0011 | 越权/超额/注入测试 |
| CAP-105 | Trace、指标、历史、反思、自改进 | `core/{traceStore,traceView,metrics,history,reflection,selfImprove}.ts` | agent-runtime | 0011 | trace 可查询、不能自改代码/权限 |
| CAP-106 | 关系型/向量记忆、用户画像 | `memory/{relational,vectorStore}`、`infrastructure/{database,userProfile}` | agent-runtime | 0011 | 容量/删除/隔离/重建 |
| CAP-107 | 前端 Agent 页面、运行面板、审批 | `pages/agent/*`、`features/agent-os`、`app/shell/ApprovalPrompt.tsx` | studio-ui | 0011 | 真实 run、审批、trace 交互 |
| CAP-118 | 用户满意度反馈与统计 | `api/routers/satisfaction.ts` | agent-runtime/app-api | 0011 | 必填/范围校验、有界存储、按时间窗统计 |
| CAP-119 | 运行时能力、工具、Agent、技能清单 | `api/routers/capabilities.ts` | app-api/studio-ui | 0011 | 不伪造未知项、风险级别、权限可见 |

## 12. 模型、训练、观测与发布

| CAP | 能力 | 旧代码证据 | 新归属 | Job | 最小验收 |
|---|---|---|---|---|---|
| CAP-110 | 模型扫描、选择、切换、卸载、健康 | `src-electron/engine/{llamaServer,nativeEngine}.js`、`modelHandlers.js` | model-client/app-api | 0005/0012 | sidecar 崩溃/重启/模型切换 |
| CAP-111 | 模型下载、校验、更新 | `modelHandlers.js`、`nativeEngineService.ts` 下载接口 | app-api/tools | 0012 | 校验和、断点/失败、磁盘空间 |
| CAP-112 | LoRA/全量训练、进度、取消、评估 | `cpp/*`、`training` 页面、workers | services/training | 0012 | GPU/CPU 场景、崩溃、指标 |
| CAP-114 | 系统资源、服务状态、日志、诊断 | `systemStats.js`、`app/shell/SystemStatsBar.tsx`、日志服务 | app-api/studio-host | 0001/0013 | 采样准确、脱敏、可导出 |
| CAP-115 | 遥测/指标、trace 关联、错误面板 | `core/metrics.ts`、API metrics | app-api/studio | 0005/0013 | 无敏感数据、可关闭、失败可见 |
| CAP-116 | 安装、便携包、升级、回滚 | `electron-builder` 配置 | studio-host/tools | 0013, **0049, 0050, 0051** | 干净机安装、sidecar/模型路径 |
| CAP-117 | 通知/邮件等外围通道 | 旧 desktop 依赖中存在 `nodemailer`，实际需求未确认 | 待定，见 OPEN-DECISIONS | 0011 | 无明确需求不实现 |

## 13. 覆盖审计附录

### 13.0 覆盖口径

覆盖单位是**用户可见能力与领域子系统**，不是旧仓库每个内部 helper 文件。判定标准：

- 旧 `god-view/engines` 下所有非纯辅助 `.ts` 文件都在附录 13.1 点名。
- 所有顶层 `pages/*` 与 `features/*` 都有 CAP 归属；其内部 helper 由所属能力负责，不单独成为新模块。
- 所有 `skills/*` 与 `agents/workers/*` 根入口、IPC handler、Agent API router、C++ 源文件在附录点名。
- 若旧 helper 代表一个独立用户行为（例如 `worldFork`、`settlement`、`imageGen`），必须升级为 CAP，不能藏在“内部实现”里。
- 取证根有四个：`apps/desktop/src`、`apps/agent-os/src`、`packages/fate-core/src`、`packages/fate-legacy`。前三个进入 §2–§12 的能力组；第四个（706 文件 / 191,663 行）是命理域的真实来源，单独见 §13.7。

### 13.1 模拟引擎文件覆盖

以下旧 `god-view/engines` 文件均已被上方能力组覆盖（不含 `index.ts` 和纯辅助类型）：

- **core**：`ChronicleArchiver`、`crossScaleProjector`、`dilemmaLogic`、`engineCadence`、`engineClock`、`engineCouplingAudit`、`engineGenreRegistry`、`engineTickProfiler`、`EraEngine`、`eventBusBlackHole`、`eventContract`、`fateAnchorService`、`moduleManifest`、`narrativeSink`、`resourceStockLedger`、`StageDirectorEngine`、`stageDirectorLogic`、`stageMoodLogic`、`stageSystem`、`suiXingCalendar`、`worldEventBridge`、`WorldEventBus`、`worldEventSinkService`、`worldEventTypes`、`worldLifecycle`、`worldMemoryProjector`、`worldScales`、`WorldStateEngine`、`worldTimeline`；事件 payload 辅助：`worldEventPayloads/{being,economy,factionWar,nature,society}`。
- **culture**：`AcademyEngine`、`ArtEntertainmentEngine`、`ConstructionEngine`、`CultureEngine`、`cultureLogic`、`CustomsEngine`、`FestivalEngine`、`LanguageScriptEngine`、`ReligionEngine`、`SportsCompetitionEngine`、`TechEngine`。
- **economy**：`AgricultureEngine`、`CommerceGuildEngine`、`ConsumptionEngine`、`CraftManufacturingEngine`、`CurrencyInflationEngine`、`currencyInflationLogic`、`EconomyEngine`、`FestivalEffectService`、`MarketEngine`、`ResourceFlowEngine`、`SteamMachineryEngine`、`TaxEngine`、`TransportationEngine`。
- **exploration**：`AdventureExplorationEngine`、`InterstellarEngine`、`MaritimeNavigationEngine`、`QuestMissionEngine`。
- **life**：`DeathCascadeEngine`、`EducationEngine`、`MedicalEngine`、`medicalLogic`、`PsychologyEngine`、`psychologyLogic`。
- **military**：`HeroEngine`、`MilitaryDetailEngine`、`WarEngine`。
- **mystic**：`AstrologyCalendarEngine`、`CultivationSystemEngine`、`DivineBacklashEngine`、`HistoricalDistortionEngine`、`MartialArtsEngine`、`MedicineAlchemyEngine`、`ProphecyDivinationEngine`、`ReincarnationKarmaEngine`。
- **nature**：`ClimateEngine`、`CreatureAgentEngine`、`DisasterEngine`、`disasterLogic`、`EcologyCatastrophe`、`EcologyConstants`、`EcologyEnergy`、`EcologyEngine`、`EcologyIndividuals`、`EcologyNutrient`、`EcologyPlant`、`EcologyReadouts`、`EcologyResourceSync`、`EcologySpeciesBirth`、`EcologyVegetation`、`EnvironmentEngine`、`GeographyTerritoryEngine`、`GeologyTerrainEngine`、`PlagueEngine`、`RaceEcologyEngine`、`WeatherEngine`。
- **politics**：`BureaucracyEngine`、`DiplomacyEngine`、`dynastyCycle`、`DynastyCycleEngine`。
- **society**：`AgentEngine`、`BeingInfluenceEngine`、`developmentPaths`、`FactionEngine`、`factionStrength`、`FamilyLineageEngine`、`InformationEngine`、`LawEngine`、`PopulationDynamicsEngine`、`SuccessionEngine`。
- **underworld**：`SecretSocietyEngine`、`SlaveryLaborEngine`、`UnderworldEngine`。

### 13.2 桌面页面与功能入口覆盖

`pages/{overview,world,being,plot,cosmic,agent,import,training,settings}` 全部在 §2–§12 有对应；`features/{agent-os,being,being-growth,cards,chat,copilot,fate-engine,god-view,group,plot,plugins,projects,script,sky,universe,world}` 均有归属。没有把 `sky` 只当 UI 装饰：它归入 CAP-017/072/073 的历法与天文映射，具体行为在 JOB-0010 提取。

页面内部关键 helper 的行为归属：

| helper | CAP |
|---|---|
| `archetypes` / `constants` / `registry` / `useVirtualWorldConfig` / `useVirtualWorldGenerator` | CAP-011/016/010 |
| `baseTabData` / `useWorldTreeForm` / `useEngineSettings` | CAP-007/018/025 |
| `useChronicleArchive` | CAP-022 |
| `usePlotGeneration` | CAP-075/091 |
| `useTrainingConfig` | CAP-112 |
| `worldImportParser` | CAP-090/093 |

### 13.3 Agent OS 覆盖

API routers、core、skills、workers、memory、MCP、security、adapters 和 agent 页面已在 CAP-090–107 覆盖。旧 `LegacyRuntime` 与 `StubRuntime` 是实现历史，不作为新架构目标；其可观察用例必须在 JOB-0011 重新提取。

显式入口核对：

- **skills**：`being_memory`、`content_generation`、`continuityCheck`、`frontendTools`、`githubTools`、`loader`、`researchAssistant`、`sceneComposer`、`webSearch`、`world_fate`、`world_rules` → CAP-091/092/094。
- **workers**：`beingEditor`、`chatCopilot`、`groupChat`、`novelImporter`、`plotWriter`、`sceneDesigner`、`settingsGuard`、`sharedImporter`、`textImporter` → CAP-090/091/095/100。
- **API routers**：`sessions`、`run`、`agents`、`crews_workers`、`process`、`contexts`、`memory`、`history`、`improve`、`skills`、`mcp`、`tools`、`approvals`、`budget`、`traces`、`metrics`、`streaming`、`being_chat`、`fate`、`data`、`frontend`、`assets`、`config`、`health`、`state`、`capabilities`、`satisfaction`、`smallGroup`、`bigGroupA`、`bigGroupB` → CAP-090–107、CAP-118/119。
- **core**：`orchestrator`、`planner`、`planRunner`、`crew`、`experts`、`expertRunner`、`workflowEngine`、`executor`、`tools`、`native_tools`、`router`、`sessionManager`、`contextCache`、`memory`、`memoryRlScorer`、`reflection`、`selfImprove`、`traceStore`、`traceView`、`metrics`、`history`、`identity`、`lifecycle`、`blueprintLoader`、`templateRegistry`、`dataRepository` → CAP-100–106。
- **security / memory / MCP**：`security/{acl,approvals,budget,sandbox,untrusted}`、`memory/{relational,vectorStore}`、`mcp/*` → CAP-103–106。
- **desktop Agent 入口**：`pages/agent/*`、`features/agent-os`、`app/shell/ApprovalPrompt.tsx`、`components/EventStreamPanel` → CAP-107。

### 13.4 桌面 IPC 与原生实现路径覆盖

旧 `src-electron/ipc` 的入口都能落回能力，不单独成为新产品 API：

| IPC 入口 | 能力 | 新归属 |
|---|---|---|
| `saveHandlers` | CAP-005 存档 | world-store/app-api |
| `worldHandlers` | CAP-004/018 世界目录与实例化 | app-api |
| `chatHandlers` / `npcChatHandlers` | CAP-078/100 聊天 | agent-runtime/world-ai |
| `npcHandlers` | CAP-056/077/079 角色数据 | app-api/world-ai |
| `plotHandlers` | CAP-075/091 剧情/写作 | world-ai/agent-runtime |
| `growthHandlers` | CAP-080 成长数据 | app-api/training |
| `modelHandlers` | CAP-110/111 模型管理 | app-api/model-client |
| `fileHandlers` | CAP-093 文件/资产 | app-api |
| `skyHandlers` | CAP-072/073 星象/历法 | fate-engine/app-api |
| `systemStats` | CAP-114 系统观测 | studio-host/app-api |
| `index` / `ipcUtils` | 边界基础设施 | 由 CAP-002 统一替代 |

旧 `cpp/src/{model_engine,context_manager,inference_pipeline,napi_binding}` 是自维护推理实现路径，不是独立产品能力。其文本推理用途由 CAP-110 的 llama-server sidecar 承接，训练用途归 CAP-112；不在新工程复制 N-API addon，除非 ADR-0003 的重估条件被真实测量触发。

### 13.5 非目标实现历史

以下代码可作行为参考，但不应成为新模块：`LegacyRuntime`、`StubRuntime`、`engineClock` 的墙钟 fan-out、Zustand 世界级 persist、Electron IPC 双份 native 契约、`worldEventSinkService` 这种巨型 sink。其用户可观察能力已归入对应 CAP，实现方式必须按新架构重做。

### 13.6 尚未确认的行为

- `nodemailer` 依赖对应的用户功能是否仍要保留，尚未确认（CAP-117）。
- 旧代码中某些只写不读/只读不显示的状态是否属于废弃字段，需要在对应 job 用行为证据判断，不能照抄。
- 全功能矩阵保证能力族与代码入口全覆盖，不等于每个旧边界行为已经逐项定义；每批仍需补该领域的详细 acceptance fixtures。

### 13.7 第四个取证根：`packages/fate-legacy`

本矩阵的能力来自四个取证根。前三个（`apps/desktop/src`、`apps/agent-os/src`、`packages/fate-core/src`）已在 §2–§12 按能力组覆盖；第四个根此前遗漏，在此补齐。

规模：706 个 TypeScript 文件、191,663 行，占含该根的旧代码总量（2,606 文件 / 630,310 行）约 30%。

桌面端直接 import 的证据：

| import 位置 | 引入能力 |
|---|---|
| `features/fate-engine/FateEditor.tsx:32`、`FateViewer.tsx:18`、`FateViewer.tsx:29` | 命盘编辑/查看 |
| `features/god-view/components/fate-details/FateReportPanel.tsx:6`、`SharedComponents.tsx:9`、`useFateContext.ts:8`、`useFateContext.ts:48` | 上帝视角命理报告 |
| `features/god-view/components/FateComparisonView.tsx:11` | 命运对比视图 |

与 CAP 的对应（**按目录与文件名语义推断，不是逐文件核对**；JOB-0010 必须建立逐文件映射表后才能删除旧工程）：

| `fate-legacy` 子树 | 语义 | 归属 |
|---|---|---|
| `core/western/{AstroEngine,aspectInterpretation,dignitiesAnalysis,houseAnalysis,lifeThemeAnalysis,elementBalance}` | 西占星盘计算与解读 | CAP-070..080 中的西占/星象能力 |
| `core/western/{westernMapToBeing,worldAstrologyRules}` | 命盘→being 映射、世界级占星规则 | 同上，连接与规则层 |
| `core/ziwei/destinyScore/{core,judgments,constants,types}` | 紫微命盘评分 | 同上，紫微/命运评分 |

该根不新增 CAP，也不改变归属；CAP 编号与总数在 R19 前为 95，R19 新增 `CAP-120` 后为 96，R22 新增 `CAP-121` 后为 97，R31 新增 `CAP-122` 后为 98，R46 新增 `CAP-123` 后为 99，R47 新增 `CAP-124` 后为 100，R48 新增 `CAP-125` 后为 101，R49 新增 `CAP-126` 后为 102，R50 新增 `CAP-127` 后为 103，R51 新增 `CAP-128` 后为 104，R52 新增 `CAP-129` 后为 **105**。
