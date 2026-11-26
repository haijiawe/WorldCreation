//! The access-control list: which tools this runtime may ever call, and whether any of them
//! may write the world.
//!
//! # Default deny, and no way to widen it from a tool
//!
//! The contract's first non-negotiable rule is that a tool not explicitly listed here is
//! denied with [`DenyCode::AclDenied`](crate::DenyCode::AclDenied). An empty [`Acl`] therefore
//! denies everything, and [`Acl::default`] is that empty ACL — a mistaken `Default::default()`
//! fails closed.
//!
//! # Read-only by construction (rule 5)
//!
//! `docs/08-security-capabilities.md` §6 requires that a self-improvement path must never be
//! able to edit its own permissions. This slice does not implement self-improvement, but the
//! type is built so a future one *cannot*: every mutating method takes `self` by value and
//! returns a new `Acl` (`with_tool`, `with_world_writes`), so widening a policy requires
//! owning it. The runtime keeps its `Acl` in a private field and hands out `&Acl` only — there
//! is no `&mut Acl` accessor anywhere, and a tool receives no `Acl` handle at all (see
//! [`ToolContext`](crate::ToolContext)). A tool can therefore *read* nothing and *change*
//! nothing about its own authority; only the embedding host, which owns the runtime, can build
//! a different ACL — and building a different ACL means constructing a different runtime, which
//! starts a different trace.

use std::collections::BTreeSet;

/// The set of tools one runtime may call, plus whether world writes are permitted at all.
///
/// Construction is explicit and additive; there is no "allow all" constructor on purpose.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Acl {
    /// Tool names that may be called. A name absent here is denied.
    allowed_tools: BTreeSet<&'static str>,
    /// Whether *any* world-writing tool may be called. This is deliberately separate from the
    /// per-tool list: allowing a tool is not the same as allowing it to mutate the world, and
    /// `docs/08-security-capabilities.md` §6 keeps `world.command`/`agent.tool.write` opt-in.
    allow_world_writes: bool,
}

impl Acl {
    /// An ACL that allows nothing. Equal to [`Acl::default`].
    #[must_use]
    pub fn deny_all() -> Self {
        Self::default()
    }

    /// Allow one tool by name, consuming and returning the ACL.
    ///
    /// Because this takes `self`, a caller that only holds `&Acl` (every tool, and every
    /// read-only view) cannot call it.
    #[must_use]
    pub fn with_tool(mut self, tool: &'static str) -> Self {
        self.allowed_tools.insert(tool);
        self
    }

    /// Allow world-writing tools, consuming and returning the ACL.
    ///
    /// This is the second gate: a tool named in the allowlist whose `writes_world` is true is
    /// still denied with [`DenyCode::WorldWriteForbidden`](crate::DenyCode::WorldWriteForbidden)
    /// unless this was called. Approvals are the third gate and never substitute for either of
    /// the first two.
    #[must_use]
    pub fn with_world_writes(mut self) -> Self {
        self.allow_world_writes = true;
        self
    }

    /// Whether `tool` is explicitly allowed.
    #[must_use]
    pub fn allows_tool(&self, tool: &str) -> bool {
        self.allowed_tools.contains(tool)
    }

    /// Whether world-writing tools are permitted at all.
    #[must_use]
    pub const fn allows_world_writes(&self) -> bool {
        self.allow_world_writes
    }

    /// The allowed tool names, in sorted order. Read-only view for audit and diagnostics.
    pub fn allowed_tools(&self) -> impl Iterator<Item = &'static str> + '_ {
        self.allowed_tools.iter().copied()
    }

    /// How many tools are allowed.
    #[must_use]
    pub fn len(&self) -> usize {
        self.allowed_tools.len()
    }

    /// Whether no tool is allowed. An empty ACL denies every call.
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
