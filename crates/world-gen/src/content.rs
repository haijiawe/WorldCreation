//! 内容数据包与生成之间的桥。
//!
//! [`crate::layers`] 不得自行读取 `assets/content`：一个去
//! 碰 JSON 的层会让“哪些数字来自数据、哪些来自代码”
//! 无法回答，也会让内容改动悄悄改变一份冻结的输出。
//! 取而代之，[`ResolvedContent`] 每次生成时由 recipe 所指定的
//! archetype 构建一次，并交给需要数据的层。
//!
//! 这里的一切都从同一个 [`ContentPack`] 借用，因此解析不分配
//! 任何东西，也不会偏离进程所加载的那个包。

use world_content::{
    ArchetypeTemplate, BiosphereRules, ContentPack, NamePattern, NamingRules, SpeciesTemplate,
    Syllables,
};

use crate::config::Archetype;
use crate::error::GenError;

/// 一次生成所需的那一片内容包，按其 archetype 解析。
#[derive(Debug, Clone, Copy)]
pub struct ResolvedContent<'a> {
    /// 该 archetype 的模板：气候偏置、元物理偏置与默认值。
    pub archetype: &'a ArchetypeTemplate,
    /// 正在生成的 archetype。
    ///
    /// 与模板并放，因为模板只携带 JSON id
    /// （`template.archetype: String`），而必须按 archetype 分支的代码
    /// ——命名解析器就是一个——需要类型化的变体。
    pub archetype_id: Archetype,
    /// 食物网与栖息地规则（L4）。
    pub biosphere: &'a BiosphereRules,
    /// 命名通道与逐 archetype 的模式偏好（L5）。
    pub naming: &'a NamingRules,
    /// 生物圈可抽取的每个物种模板（L4）。
    pub species: &'a [SpeciesTemplate],
    /// 每个命名模式，供把通道变成名字的解析器使用。
    pub patterns: &'a [NamePattern],
    /// 该解析器所消费的音节清单（L5）。
    pub syllables: &'a Syllables,
}

impl<'a> ResolvedContent<'a> {
    /// 解析 `archetype` 的内容。
    ///
    /// # Errors
    ///
    /// 当包中没有 `archetype` 的模板时返回 [`GenError::Content`]。包
    /// 随附全部十一个 archetype，且 [`ContentPack::embedded`] 已校验
    /// 它们的 id，因此这里触发意味着内容与代码不一致——属于创作错误，
    /// 不是 recipe 错误。
    pub fn resolve(pack: &'a ContentPack, archetype: Archetype) -> Result<Self, GenError> {
        let id = archetype.as_str();
        let template = pack.archetype(id).ok_or_else(|| {
            GenError::content(
                "templates/world.json",
                format!("no archetype template for `{id}`"),
            )
        })?;
        Ok(Self {
            archetype: template,
            archetype_id: archetype,
            biosphere: pack.biosphere_rules(),
            naming: pack.naming_rules(),
            species: pack.species_templates(),
            patterns: pack.patterns(),
            syllables: pack.syllables(),
        })
    }

    /// 该 archetype 偏好的命名模式，按内容顺序。
    ///
    /// 包在 `rules/naming.json` 中列出逐 archetype 的模式偏好；
    /// 一个不指向任何模式的模式 id 是创作错误，包加载器已会拒绝，
    /// 因此缺失的模式在这里直接跳过。
    #[must_use]
    pub fn archetype_patterns(&self) -> Vec<&'a NamePattern> {
        let Some(ids) = self
            .naming
            .archetype_patterns
            .get(self.archetype_id.as_str())
        else {
            return Vec::new();
        };
        ids.iter()
            .filter_map(|id| self.patterns.iter().find(|pattern| &pattern.id == id))
            .collect()
    }
}
