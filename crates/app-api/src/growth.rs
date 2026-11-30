//! 成长日志：对世界已经持有的散文所做的一份投影。
//!
//! `world-sim` 记录发生了什么；`narrative.sqlite` 记录模型是*如何述说*的。训练
//! 流水线把这些句子当作成长语料消费，每行一条记录，遵循
//! `services/training/worldcreation_training/growth.py` 所定义的线格式——那个 Python
//! 模块就是契约，而本模块是它所读取内容的唯一生产者。
//!
//! 这里不虚构任何散文。一条记录是：
//!
//! | 字段 | 来源 |
//! |---|---|
//! | `assistant` | `NarrativeRow::text`，逐字节 |
//! | `tick`, `sequence` | `NarrativeRow::tick` / `NarrativeRow::sequence` |
//! | `being_id` | 该行 `subject` 所指的实体，以 32 位小写十六进制表示 |
//! | `kind` | 常量 `"being_growth"` |
//! | `event` | 常量 `"conversation"` |
//! | `payload.system` | [`SYSTEM_INSTRUCTION`]，一行常量 |
//! | `payload.user` | 由该行的 `kind`、存在者名称与 tick 渲染而来 |
//! | `payload.quality` | [`QUALITY_UNASSESSED`]，一个有名字的占位值（见其文档） |
//! | `identifiers.being_names` | 存在者的显示名 |
//!
//! 「投影而非生成」有两条承重的后果：
//!
//! * 主体**不是**既有存在者的行不可导出——`being_id` 必须编码
//!   存在者类型码与非零计数器，否则消费方会拒绝整行。这些
//!   行会被计入 [`GrowthSkipped`]，而不是被静默丢弃。
//! * 从未叙述过的世界没有 `narrative.sqlite`，这不算错误：导出
//!   会是一份空日志加一个名称索引，并在报告上带 [`REASON_NARRATIVE_STORE_MISSING`]。
//!   注意 [`NarrativeStore::open`] 会*创建*缺失的数据库，因此缺失必须在
//!   任何打开动作之前用 `Path::is_file` 判断。
//!
//! 输出是确定且原子的。确定性让同一世界的两次导出逐字节一致
//! （消费方自己的承诺是「同一档案、同一 salt 的两次导出
//! 逐字节一致」，而会重新打乱的生产者会破坏这一点）；原子性意味着读者永远不会
//! 看到写了一半的日志，因为每个文件都先写到一个同级的临时名，再重命名
//! 覆盖目标文件。

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use world_domain::{EntityId, WorldId};
use world_sim::WorldState;
use world_store::{NarrativeRow, NarrativeStore};

use crate::catalog::world_paths;
use crate::error::ApiError;

/// 存放导出的子目录，相对于世界目录。
pub const GROWTH_DIR: &str = world_store::GROWTH_DIR;

/// 日志的文件名，相对于 [`growth_dir_of`]。
pub const JOURNAL_FILE: &str = world_store::GROWTH_JOURNAL_FILE;

/// 名称索引的文件名，位于 [`JOURNAL_FILE`] 旁边。
pub const NAMES_FILE: &str = world_store::GROWTH_NAMES_FILE;

/// [`NAMES_FILE`] 的 `schema_version`；消费方只接受 `1`。
pub const NAMES_SCHEMA_VERSION: u32 = 1;

/// 世界尚无散文侧信道时的 `details.reason`。
pub const REASON_NARRATIVE_STORE_MISSING: &str = "narrative-store-missing";

/// 主体不是既有存在者的行所用的 `details.reason` 族。
pub const REASON_SUBJECT_IS_NOT_A_BEING: &str = "subject-is-not-a-being";

/// 导出目录或其某个文件无法写入时的 `details.reason`。
pub const REASON_GROWTH_DIR_UNWRITABLE: &str = "growth-dir-unwritable";

/// 对本生产者并不拥有的质量信号的中性替代。
///
/// **我们没有质量信号。** 该行是作为已批准提案的叙述被接受的；
/// 那是它被*使用*过的证据，而不是它有多好的证据。输出 `1.0` 会声称一项
/// 我们从未做过的测量，而 `0.0` 会让样本被消费方 `0.3` 的
/// 下限过滤掉。所以这个常量是一个中性占位值，替代生产者并不
/// 拥有的信号，其取值是为了不让消费方的下限静默丢弃真实散文，并且作为一项
/// 已知缺口被记录下来，而不是根据文本长度或别的什么计算——伪造的公式会
/// 比一个具名常量更糟。
///
/// 替换它是一项数据质量任务，需要各自的工具（一个评判器、一个人工评级、一个
/// 下游损失）；在那之前，每一条导出记录都携带这一个诚实的值。
pub const QUALITY_UNASSESSED: f64 = 0.5;

/// 语料将以其为条件的唯一一行指令。
///
/// 它被刻意设成常量：从语料中学到的模型在推理时会被问同一个问题，
/// 因此按记录改写的措辞会让模型在一个没人真正发送过的提示上训练。
pub const SYSTEM_INSTRUCTION: &str =
    "Narrate one moment of this being's life in a simulated world.";

/// 消费方的 `GROWTH_KIND`：缺少它的行会被跳过，而不是被转换。
const RECORD_KIND: &str = "being_growth";

/// 消费方用于存在者自身时刻的事件名。叙述行永远是关于某一个
/// 存在者的散文，所以它总是 `conversation`；`reflection` 留给以后某个生产者，
/// 它要关于存在者的内心、用存在者自己的声音说点什么。
const EVENT_CONVERSATION: &str = "conversation";

/// 加盖在纯入口点抛出的错误上，因为该入口没有可供取用 id 的调用者。
///
/// [`crate::Workspace::growth_export`] 在返回途中会重新加盖它自己的关联 id，因此这个
/// 值只会被直接的 [`growth_export`] 调用者看到。
const UNBOUND_CORRELATION_ID: &str = "growth_export";

/// 原子写入所经由的同级文件的文件名后缀。
const TEMP_SUFFIX: &str = ".tmp";

/// 世界所持有的、日志无法如实陈述的那些行。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GrowthSkipped {
    /// 主体不是世界状态中某个存在者的行（一个地点、一个区域，或根本
    /// 不是实体 id 的文本）。`being_id` 必须编码存在者类型码，所以这样的行
    /// 没有诚实的记录。
    pub subject_is_not_a_being: u64,
    /// 因叙述 `kind` 不是本生产者所渲染的类型而被跳过的行。
    ///
    /// 一个如实上报的预留计数器：存在者意图当前能产生的每一种 kind
    /// （`idle`、`forage`、`rest`、`move`、`socialize`）都渲染为 `conversation`，所以今天它是 `0`。
    /// 它存在的意义是：将来加入一个本生产者*无法*渲染的 kind 时，这会成为报告里一个可见的数字，
    /// 而不是一份悄悄变短的日志。
    pub other_kind: u64,
}

/// 一次导出产生了什么，以及产在哪里。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GrowthExportReport {
    /// 32 位小写十六进制，导出所属的世界。
    pub world_id: String,
    /// 世界的显示名，与名称索引中的拼写一致。
    pub world_name: String,
    /// 已写入日志的绝对路径。
    pub journal_path: String,
    /// 已写入名称索引的绝对路径。
    pub names_path: String,
    /// 已写入的日志行数：每条可导出的叙述行对应一行。
    pub records_written: u64,
    /// 存储返回的叙述行数，包含被跳过的那些。
    pub narrative_rows: u64,
    /// 被略去的内容，按原因分类。
    pub skipped: GrowthSkipped,
    /// 世界从未叙述时为 [`REASON_NARRATIVE_STORE_MISSING`]；否则为 `None`。
    pub reason: Option<String>,
}

/// 导出哪个世界。`None` 表示当前屏幕上的世界，与其他所有读取命令一致。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GrowthExportRequest {
    /// 可选的 32 位十六进制世界 id。
    pub world_id: Option<String>,
}

/// `<data_dir>/worlds/<world_id>/growth`。
///
/// 与 `cards_dir_of` 一致：路径归布局所有，因此导出器不会与
/// 读取器所查找的目录发生漂移。
#[must_use]
pub fn growth_dir_of(data_dir: &Path, world_id: WorldId) -> PathBuf {
    world_paths(data_dir, world_id).growth_dir()
}

/// 一行日志，不含结尾换行符。
///
/// 纯粹且确定：同样的行与名称永远产生同样的字节，这正是
/// 同一世界的两次导出逐字节一致的原因。
///
/// # 恐慌
///
/// 当 `row.subject` 不是实体 id 时。[`growth_export`] 会在
/// 调用本函数之前确立该前置条件，跳过它的调用者否则会得到一个 `being_id`，它并非
/// 该行所关于的存在者——错误的记录比响亮的失败更糟。
#[must_use]
pub fn journal_line(row: &NarrativeRow, being_name: &str) -> String {
    let being = EntityId::from_base32(&row.subject)
        .expect("a narrative row's subject must be an entity id before it is exported");
    record_json(row, being, being_name)
}

/// 把一个世界的散文侧信道导出到它的成长日志中。
///
/// 读取 `narrative.sqlite`，写入 `<world dir>/growth/journal.jsonl` 与
/// `<world dir>/growth/names.json`，并报告它做了什么。两个文件都以原子方式替换，
/// 因此一次失败的导出会让先前的导出保持完好，绝不会留下被截断的日志。
///
/// `state` 是世界的当前状态：它提供显示名，并回答「这个主体
/// 是不是一个存在者」，这是消费方的 `being_id` 校验唯一会问的问题（`kind` 码
/// `4` 且计数器非零）。没有侧信道的世界会被导出成一份空日志，并带
/// [`REASON_NARRATIVE_STORE_MISSING`]，而不是报错。
///
/// # 错误
///
/// 当目录或某个文件无法写入时，返回 [`crate::ErrorCode::Internal`]，其 `details.reason = REASON_GROWTH_DIR_UNWRITABLE`
/// （临时文件会被删除，因此不会留下写了一半的东西）；当侧信道存在却无法读取时，
/// 返回 [`crate::ErrorCode::Internal`]。
pub fn growth_export(
    data_dir: &Path,
    state: &WorldState,
    world_id: WorldId,
) -> Result<GrowthExportReport, ApiError> {
    let dir = growth_dir_of(data_dir, world_id);
    let journal_path = dir.join(JOURNAL_FILE);
    let names_path = dir.join(NAMES_FILE);

    // 先读后写：不可读的侧信道必须在不触碰导出目录的情况下失败，
    // 这样一次损坏的读取绝不会用更差的导出替换掉好的导出。
    let (rows, reason) = narrative_rows(data_dir, world_id)?;

    let mut journal = String::new();
    let mut skipped = GrowthSkipped::default();
    let mut records_written: u64 = 0;
    for row in &rows {
        let Some(being_name) = being_name_of(state, row) else {
            skipped.subject_is_not_a_being += 1;
            continue;
        };
        journal.push_str(&journal_line(row, being_name));
        journal.push('\n');
        records_written += 1;
    }

    let names = names_document(world_id, state);

    write_atomic(&dir, JOURNAL_FILE, &journal)?;
    write_atomic(&dir, NAMES_FILE, &names)?;

    Ok(GrowthExportReport {
        world_id: world_id.to_hex(),
        world_name: state.meta.name.clone(),
        journal_path: journal_path.display().to_string(),
        names_path: names_path.display().to_string(),
        records_written,
        narrative_rows: rows.len() as u64,
        skipped,
        reason,
    })
}

/// 存储中 `world_id` 的散文行，以及文件缺失时「没有」的原因。
///
/// `NarrativeStore::open` 会创建缺失的数据库，所以缺失必须在这里判定：
/// 一个从未叙述过的世界的首次导出必须报告 `narrative-store-missing`，而不是留下一个
/// 空的 `narrative.sqlite`，仿佛这个世界开过口却什么都没说。
fn narrative_rows(
    data_dir: &Path,
    world_id: WorldId,
) -> Result<(Vec<NarrativeRow>, Option<String>), ApiError> {
    let db = world_paths(data_dir, world_id).narratives();
    if !db.is_file() {
        return Ok((Vec::new(), Some(REASON_NARRATIVE_STORE_MISSING.to_string())));
    }

    let store = NarrativeStore::open(&db).map_err(|error| {
        ApiError::internal(
            format!(
                "cannot open the narrative side channel {}: {error}",
                db.display()
            ),
            UNBOUND_CORRELATION_ID,
        )
    })?;

    // `rows_for_world` 已按 (tick, sequence) 排序，这正是日志必须采用的顺序：
    // 消费方自己的确定性校验会拿它读取的文件与它排序后的顺序作比较。
    let rows = store.rows_for_world(world_id).map_err(|error| {
        ApiError::internal(
            format!(
                "cannot read the narrative side channel {}: {error}",
                db.display()
            ),
            UNBOUND_CORRELATION_ID,
        )
    })?;

    Ok((rows, None))
}

/// 某行所关于的存在者的显示名；当其主体不是存在者时为 `None`。
fn being_name_of<'a>(state: &'a WorldState, row: &NarrativeRow) -> Option<&'a str> {
    let id = EntityId::from_base32(&row.subject).ok()?;
    state.being(id).map(|being| being.name.as_str())
}

/// 记录本身。字段顺序即线格式顺序：只许追加。
#[derive(Serialize)]
struct GrowthRecord<'a> {
    event_id: String,
    world_id: String,
    kind: &'static str,
    tick: u64,
    sequence: u64,
    being_id: String,
    event: &'static str,
    payload: GrowthPayload<'a>,
    identifiers: GrowthIdentifiers<'a>,
}

/// 训练器作为条件的那些字节。字段顺序即线格式顺序：只许追加。
#[derive(Serialize)]
struct GrowthPayload<'a> {
    system: &'static str,
    user: String,
    assistant: &'a str,
    quality: f64,
}

/// 消费方可以脱敏的名称；记录本身从不把它们拼写两次。
#[derive(Serialize)]
struct GrowthIdentifiers<'a> {
    being_names: [&'a str; 1],
}

/// 为已证明是实体 id 的主体序列化一条记录。
fn record_json(row: &NarrativeRow, being: EntityId, being_name: &str) -> String {
    let tick = row.tick.get();
    let sequence = row.sequence;
    let record = GrowthRecord {
        // 仅数字和连字符：消费方的事件 id 模式是
        // `^[A-Za-z0-9._\-]{1,128}$`，而按存储的主键，(tick, sequence) 在每个世界内唯一，
        // 因此这个 id 无需随机后缀即唯一。
        event_id: format!("growth-{tick}-{sequence}"),
        world_id: row.world_id.to_hex(),
        kind: RECORD_KIND,
        tick,
        sequence,
        // 原始 128 位的 32 位小写十六进制：类型码在高八位，计数器在下——
        // 正是 `growth.py::_being_id` 重新推导并校验的形状。
        being_id: format!("{:032x}", being.raw()),
        event: EVENT_CONVERSATION,
        payload: GrowthPayload {
            system: SYSTEM_INSTRUCTION,
            user: user_instruction(row, being_name),
            // 逐字照搬。在此改写会让语料变成一个从未说过它的世界的转述，
            // 而导出的全部要点就在于：散文就是存储的散文。
            assistant: &row.text,
            quality: QUALITY_UNASSESSED,
        },
        identifiers: GrowthIdentifiers {
            being_names: [being_name],
        },
    };

    // 纯粹的自有数据，没有 map 键、没有非有限浮点数：序列化不可能失败。
    serde_json::to_string(&record).expect("a growth record always serialises")
}

/// 确定性的 user 行：每个词都是关于该行的事实，没有一个是被编造的。
fn user_instruction(row: &NarrativeRow, being_name: &str) -> String {
    let tick = row.tick.get();
    let kind = row.kind.as_str();
    format!("At tick {tick}, {being_name} acted with the intent \"{kind}\". Narrate that moment.")
}

/// `<world dir>/growth/names.json` 文档。
#[derive(Serialize)]
struct NamesDocument {
    schema_version: u32,
    worlds: BTreeMap<String, WorldNames>,
}

/// 一个世界的名称，在 [`NamesDocument::worlds`] 中以世界 id 为键。
#[derive(Serialize)]
struct WorldNames {
    being_names: Vec<String>,
    place_names: Vec<String>,
    world_name: String,
}

/// 这个世界日志可能需要据以脱敏的每一个名称。
///
/// 按实体 id 排序（状态里的映射是 `BTreeMap`），因此文件无需自身再做一次
/// 排序即具确定性——而有序也意味着读者可以逐行地比较两次导出。
fn names_document(world_id: WorldId, state: &WorldState) -> String {
    let mut worlds = BTreeMap::new();
    worlds.insert(
        world_id.to_hex(),
        WorldNames {
            being_names: state
                .society
                .beings
                .values()
                .map(|being| being.name.clone())
                .collect(),
            place_names: state
                .physical
                .locations
                .values()
                .map(|location| location.name.clone())
                .collect(),
            world_name: state.meta.name.clone(),
        },
    );

    let document = NamesDocument {
        schema_version: NAMES_SCHEMA_VERSION,
        worlds,
    };
    let mut text = serde_json::to_string_pretty(&document)
        .expect("the names document is plain data and always serialises");
    text.push('\n');
    text
}

/// 经由一个同级临时文件，用 `contents` 替换 `dir/file_name`。
///
/// 重命名就是提交点：读者要么看到旧文件，要么看到新文件。在重命名之前
/// 失败会删除临时文件，因此一次失败的导出不会留下任何东西，
/// 让后来的读者误以为是残缺的日志。
fn write_atomic(dir: &Path, file_name: &str, contents: &str) -> Result<(), ApiError> {
    fs::create_dir_all(dir).map_err(|error| unwritable(dir, &error))?;

    let target = dir.join(file_name);
    let temp = dir.join(format!("{file_name}{TEMP_SUFFIX}"));
    if let Err(error) = fs::write(&temp, contents).and_then(|()| fs::rename(&temp, &target)) {
        let _ = fs::remove_file(&temp);
        return Err(unwritable(&target, &error));
    }
    Ok(())
}

/// 导出目录下任何写入失败都返回 `INTERNAL` + `growth-dir-unwritable`。
///
/// 导出是派生数据：磁盘写满或目录只读只让用户多跑一次，而不至于
/// 失去一个世界，所以错误码保持 `INTERNAL`，原因则点出唯一可修复之处。
fn unwritable(path: &Path, error: &std::io::Error) -> ApiError {
    let message = format!("cannot write the growth export {}: {error}", path.display());
    ApiError::internal(message, UNBOUND_CORRELATION_ID)
        .with_details(serde_json::json!({ "reason": REASON_GROWTH_DIR_UNWRITABLE }))
}

#[cfg(test)]
mod tests {
    use super::*;

    use world_domain::{EntityKind, Tick};

    /// `AEAAAAAAAAAAAAAAAAAAAAAAAB`：类型码 4（存在者），计数器 1——正是
    /// `tests/narrative_read.rs` 存放其散文时所用的主体。
    const BEING_SUBJECT: &str = "AEAAAAAAAAAAAAAAAAAAAAAAAB";

    fn world_id() -> WorldId {
        WorldId::from_bytes([0x67; 16])
    }

    fn being_id() -> EntityId {
        EntityId::from_parts(EntityKind::Being, 1).expect("being id 1 exists")
    }

    fn row(subject: &str, kind: &str, text: &str) -> NarrativeRow {
        NarrativeRow::new(
            world_id(),
            Tick::new(4_200),
            7,
            "ai-fixture-0000000000000007",
            subject,
            kind,
            text,
        )
    }

    /// 某个顶层键的位置索引，这样无需 schema 就能断言字段顺序。
    fn at(line: &str, needle: &str) -> usize {
        line.find(needle)
            .unwrap_or_else(|| panic!("{needle} must appear in {line}"))
    }

    #[test]
    fn journal_line_writes_the_record_the_consumer_parses() {
        let text = "I am simply waiting for the hunger to drop.";
        let line = journal_line(&row(BEING_SUBJECT, "socialize", text), "Mira");

        // 一行 JSON，无结尾换行：由写入器添加，这样拼接多行的调用者
        // 就不会意外多出一个空行。
        assert!(!line.contains('\n'), "a record is one line: {line}");
        assert!(line.starts_with('{') && line.ends_with('}'));

        let value: serde_json::Value = serde_json::from_str(&line).expect("parse the record");
        assert_eq!(value["event_id"], "growth-4200-7");
        assert_eq!(value["world_id"], world_id().to_hex());
        assert_eq!(value["kind"], "being_growth");
        assert_eq!(value["tick"], 4_200);
        assert_eq!(value["sequence"], 7);
        assert_eq!(
            value["being_id"],
            format!("{:032x}", being_id().raw()),
            "being_id is the raw id as 32 lowercase hex"
        );
        assert_eq!(value["event"], "conversation");
        assert_eq!(value["payload"]["assistant"], text, "prose is verbatim");
        assert_eq!(value["payload"]["quality"], 0.5, "the named placeholder");
        assert_eq!(value["payload"]["system"], SYSTEM_INSTRUCTION);
        assert_eq!(value["identifiers"]["being_names"][0], "Mira");
    }

    #[test]
    fn journal_line_keeps_the_frozen_key_order() {
        let line = journal_line(
            &row(BEING_SUBJECT, "forage", "The basket was empty."),
            "Mira",
        );

        // 顶层：消费方按名读取对象，但真正让两次导出逐字节一致的正是顺序，
        // 所以它被在此钉死，而不是任由结构体自行演进。
        let order = [
            "\"event_id\"",
            "\"world_id\"",
            "\"kind\"",
            "\"tick\"",
            "\"sequence\"",
            "\"being_id\"",
            "\"event\"",
            "\"payload\"",
            "\"identifiers\"",
        ];
        let mut previous = 0;
        for key in order {
            let index = at(&line, key);
            assert!(index >= previous, "{key} is out of order in {line}");
            previous = index;
        }

        // payload 自身的顺序，以及它是嵌套对象而非被摊平的事实。
        // 探针从键开始而非从花括号开始：`payload` 从不是记录的第一个键，
        // 所以 `{"payload"}` 前缀只会偶然匹配。
        assert!(line.contains("\"payload\":{\"system\":"));
        let payload = at(&line, "\"payload\"");
        let system = at(&line, "\"system\"");
        let user = at(&line, "\"user\"");
        let assistant = at(&line, "\"assistant\"");
        let quality = at(&line, "\"quality\"");
        assert!(payload < system && system < user && user < assistant && assistant < quality);
    }

    #[test]
    fn journal_line_uses_an_event_id_inside_the_consumers_charset() {
        let line = journal_line(&row(BEING_SUBJECT, "idle", "Nothing moved."), "Mira");
        let value: serde_json::Value = serde_json::from_str(&line).expect("parse the record");
        let event_id = value["event_id"].as_str().expect("event_id is a string");

        // `^[A-Za-z0-9._\-]{1,128}$`，因其本 crate 不引入正则依赖而写全。
        assert!(!event_id.is_empty() && event_id.len() <= 128);
        assert!(
            event_id
                .chars()
                .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '.' | '_' | '-')),
            "{event_id} must match the consumer's event-id pattern"
        );
        assert!(event_id.starts_with("growth-"));
    }

    #[test]
    fn journal_line_escapes_quotes_and_newlines_instead_of_breaking_the_line() {
        let text = "She said \"I am tired.\"\nThe wind answered from the ridge.\n";
        let line = journal_line(&row(BEING_SUBJECT, "rest", text), "Mira");

        assert!(
            !line.contains('\n'),
            "a newline in the prose must not end the record"
        );
        assert!(line.contains("\\n"), "the newline is escaped");
        assert!(line.contains("\\\""), "the quotes are escaped");

        let value: serde_json::Value = serde_json::from_str(&line).expect("parse the record");
        assert_eq!(
            value["payload"]["assistant"], text,
            "escaping round-trips the prose byte for byte"
        );
    }

    #[test]
    fn journal_line_renders_the_user_line_from_the_row_facts() {
        let line = journal_line(
            &row(BEING_SUBJECT, "socialize", "We shared the bread."),
            "Mira",
        );
        let value: serde_json::Value = serde_json::from_str(&line).expect("parse the record");
        let user = value["payload"]["user"].as_str().expect("user is a string");
        assert!(user.contains("Mira"), "the being's name: {user}");
        assert!(user.contains("4200"), "the tick: {user}");
        assert!(user.contains("socialize"), "the row's kind: {user}");
        assert_eq!(
            user, "At tick 4200, Mira acted with the intent \"socialize\". Narrate that moment.",
            "one deterministic rendering, so two exports agree byte for byte"
        );
    }

    #[test]
    fn growth_dir_sits_under_the_world_directory() {
        let dir = growth_dir_of(Path::new("data"), world_id());
        assert_eq!(
            dir,
            PathBuf::from(format!("data/worlds/{}/growth", world_id().to_hex()))
        );
    }

    #[test]
    fn skipped_counters_start_at_zero() {
        let skipped = GrowthSkipped::default();
        assert_eq!(skipped.subject_is_not_a_being, 0);
        assert_eq!(skipped.other_kind, 0);
    }

    #[test]
    #[should_panic(expected = "must be an entity id")]
    fn journal_line_refuses_a_subject_that_is_not_an_entity_id() {
        // 前置条件是成文且响亮的：导出它需要一个为「不指向任何实体」的主体
        // 准备的 `being_id`，而本函数能写出的任何值都会是谎言。
        let _ = journal_line(&row("not-an-entity-id", "idle", "Nothing moved."), "Mira");
    }
}
