//! 访问控制列表：本运行时可能调用的工具，以及其中是否有任何工具
//! 可以写世界。
//!
//! # 默认拒绝，且无法从工具内部拓宽
//!
//! 契约的第一条不可协商规则是：这里未显式列出的工具
//! 以 [`DenyCode::AclDenied`](crate::DenyCode::AclDenied) 被拒绝。因此空的 [`Acl`]
//! 拒绝一切，而 [`Acl::default`] 就是那个空 ACL —— 一次误写的 `Default::default()`
//! 会失败关闭。
//!
//! # 构造上只读（规则 5）
//!
//! `docs/08-security-capabilities.md` §6 要求自我改进路径绝不能
//! 编辑自己的权限。本切片未实现自我改进，但类型被设计成让未来的实现*无法*做到：
//! 每个变更方法都按值取 `self` 并
//! 返回新的 `Acl`（`with_tool`、`with_world_writes`），所以拓宽策略需要
//! 拥有它。运行时把 `Acl` 保存在私有字段中，只分发 `&Acl` ——
//! 任何地方都没有 `&mut Acl` 访问器，工具根本拿不到 `Acl` 句柄（见
//! [`ToolContext`](crate::ToolContext)）。因此工具对自己权限既*读*不到任何东西，也
//! *改*不了任何东西；只有拥有运行时的嵌入宿主才能构建
//! 不同的 ACL —— 而构建不同的 ACL 意味着构造不同的运行时，
//! 也就是开始不同的 trace。

use std::collections::BTreeSet;

/// 一个运行时可能调用的工具集合，加上是否允许写世界。
///
/// 构造是显式且累加的；有意没有“全部允许”构造器。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Acl {
    /// 可以被调用的工具名。此处缺失的名字即被拒绝。
    allowed_tools: BTreeSet<&'static str>,
    /// 是否允许调用*任何*写世界的工具。这有意与
    /// 逐工具列表分开：允许一个工具不等于允许它变更世界，
    /// 而 `docs/08-security-capabilities.md` §6 让 `world.command`/`agent.tool.write` 保持选择加入。
    allow_world_writes: bool,
}

impl Acl {
    /// 一个什么都不允许的 ACL。等于 [`Acl::default`]。
    #[must_use]
    pub fn deny_all() -> Self {
        Self::default()
    }

    /// 按名字允许一个工具，消耗并返回 ACL。
    ///
    /// 因为这取 `self`，只持有 `&Acl` 的调用方（每个工具、每个
    /// 只读视图）无法调用它。
    #[must_use]
    pub fn with_tool(mut self, tool: &'static str) -> Self {
        self.allowed_tools.insert(tool);
        self
    }

    /// 允许写世界的工具，消耗并返回 ACL。
    ///
    /// 这是第二道门：在允许列表中且 `writes_world` 为真的工具
    /// 仍会以 [`DenyCode::WorldWriteForbidden`](crate::DenyCode::WorldWriteForbidden) 被拒绝，
    /// 除非调用了本方法。审批是第三道门，永不替代前两道
    /// 中的任何一道。
    #[must_use]
    pub fn with_world_writes(mut self) -> Self {
        self.allow_world_writes = true;
        self
    }

    /// `tool` 是否被显式允许。
    #[must_use]
    pub fn allows_tool(&self, tool: &str) -> bool {
        self.allowed_tools.contains(tool)
    }

    /// 是否允许写世界的工具。
    #[must_use]
    pub const fn allows_world_writes(&self) -> bool {
        self.allow_world_writes
    }

    /// 允许的工具名，按排序顺序。只读视图，用于审计与诊断。
    pub fn allowed_tools(&self) -> impl Iterator<Item = &'static str> + '_ {
        self.allowed_tools.iter().copied()
    }

    /// 允许多少个工具。
    #[must_use]
    pub fn len(&self) -> usize {
        self.allowed_tools.len()
    }

    /// 是否没有任何工具被允许。空 ACL 拒绝每一次调用。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.allowed_tools.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_acl_denies_everything() {
        let acl = Acl::default();
        assert!(acl.is_empty());
        assert!(!acl.allows_tool("read_world"));
        assert!(!acl.allows_tool(""));
        assert!(!acl.allows_world_writes());
        assert_eq!(acl, Acl::deny_all());
    }

    #[test]
    fn allowing_a_tool_does_not_allow_world_writes() {
        let acl = Acl::deny_all().with_tool("spawn_entity");
        assert!(acl.allows_tool("spawn_entity"));
        assert!(!acl.allows_world_writes(), "tool allow != write allow");
        assert!(!acl.allows_tool("despawn_entity"), "others stay denied");
        assert_eq!(acl.allowed_tools().collect::<Vec<_>>(), ["spawn_entity"]);
    }

    #[test]
    fn world_writes_are_a_separate_switch_and_do_not_allow_tools() {
        let acl = Acl::deny_all().with_world_writes();
        assert!(acl.allows_world_writes());
        assert!(!acl.allows_tool("spawn_entity"));
        assert!(acl.is_empty());
    }

    #[test]
    fn building_an_acl_never_mutates_the_original() {
        let base = Acl::deny_all().with_tool("read_world");
        let widened = base.clone().with_tool("spawn_entity").with_world_writes();
        assert!(!base.allows_tool("spawn_entity"), "base must be untouched");
        assert!(!base.allows_world_writes());
        assert!(widened.allows_tool("spawn_entity"));
        assert_eq!(widened.len(), 2);
    }
}
