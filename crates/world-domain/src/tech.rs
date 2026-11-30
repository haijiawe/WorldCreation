//! 技术阶梯，只定义一次。
//!
//! # 为何放在这里
//!
//! 技术阶梯跨越生成器/模拟的边界：`world-gen` 决定新生成的世界从哪些阶梯起步，
//! `world-sim` 决定下一级可以发现哪一级。两个 crate 不允许互相依赖（`docs/dependency-rules.json`），
//! 因此过去各自声明了阶梯——`world_gen::layers::civilization::TechId` 与 `world_sim::society::TechNode`。
//! 同一套词汇有两份声明就是多了一份，而且已经出现漂移：`TechNode::as_str` 返回 `"Fire"`/`"SteamPower"`，
//! 而 `TechId` 返回 `"fire"`/`"steam_power"`，导致按名称匹配的转换（它们各自文档描述的做法）
//! 在全部八级上都失败了。
//!
//! 现在阶梯放在这里，两个 crate 都能访问，并各自以自身名字重新导出：
//!
//! - `world_sim::society::TechNode`
//! - `world_gen::layers::civilization::TechId`
//!
//! 它们是同一个类型，因此拼写或顺序不可能再不一致：这里的任何改动双方都能看到，
//! 某一侧若重新引入私有副本，就无法针对共享定义通过编译。
//!
//! # 线格式
//!
//! 和本 crate 的其它词汇一样，这是 `closed_enum!` 词汇：人类可读格式保存稳定的文本名
//! （`"fire"` .. `"spaceflight"`），二进制格式保存声明的 `u8` 编码（`0` .. `7`）。
//! 这些文本名正是 `world-gen` 自 JOB-0008 起写入生成世界的名字，因此生成器的字节不变。

closed_enum! {
    /// 技术阶梯中的一级。
    ///
    /// 阶梯是**前缀闭合**的：只有当前面每一级都被发现后，才能发现某一节点，
    /// 所以“世界掌握了 `Writing`”确实意味着“世界掌握了 `Fire`”。
    /// [`TechNode::prerequisites`] 是让该规则显式可见的切片，模拟会拒绝跳过某一级的发现。
    ///
    /// 声明顺序*就是*阶梯顺序，编码就是位置：新增阶梯时使用下一个未用编码，
    /// 绝不要给已有项重新编号。
    pub enum TechNode {
        /// 对火的受控使用。
        Fire = 0 => "fire",
        /// 有意识的种植。
        Agriculture = 1 => "agriculture",
        /// 金属冶炼与加工。
        Metallurgy = 2 => "metallurgy",
        /// 把语言记录在头脑之外。
        Writing = 3 => "writing",
        /// 把热转化为运动。
        SteamPower = 4 => "steam_power",
        /// 把运动转化为电流。
        Electricity = 5 => "electricity",
        /// 可编程计算。
        Computing = 6 => "computing",
        /// 离开这个世界。
        Spaceflight = 7 => "spaceflight",
    }
}

impl TechNode {
    /// 在发现本级之前必须先发现的所有阶梯。
    ///
    /// 从 [`TechNode::ALL`] 切片得到，因此前缀只定义一次、只有一个顺序，
    /// 长度取自节点自身的编码，而不是第二张表。
    #[must_use]
    pub fn prerequisites(self) -> &'static [Self] {
        let end = usize::from(self.code());
        &Self::ALL[..end]
    }

    /// 本级之后的下一级；在 [`TechNode::Spaceflight`] 处为 `None`。
    #[must_use]
    pub fn next(self) -> Option<Self> {
        Self::from_code(self.code().checked_add(1)?)
    }
}

impl Default for TechNode {
    /// 阶梯从 [`TechNode::Fire`] 开始，新世界默认掌握这一级。
    fn default() -> Self {
        Self::Fire
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    /// 八个文本名，只写一次，作为冻结的线契约。
    ///
    /// 这个列表刻意手写：它是*固定钉*，而不是第二份定义。
    /// 新增、改名或重排一级都会让本测试失败，而不是悄悄改变所有已存世界的字节。
    const FROZEN_TEXT: [&str; 8] = [
        "fire",
        "agriculture",
        "metallurgy",
        "writing",
        "steam_power",
        "electricity",
        "computing",
        "spaceflight",
    ];

    #[test]
    fn every_code_is_its_position_in_all() {
        assert_eq!(TechNode::ALL.len(), TechNode::COUNT);
        for (position, tech) in TechNode::ALL.iter().enumerate() {
            assert_eq!(
                usize::from(tech.code()),
                position,
                "{} is not at ladder position {position}",
                tech.as_str()
            );
            assert_eq!(TechNode::from_code(tech.code()), Some(*tech));
            assert_eq!(TechNode::from_text(tech.as_str()), Some(*tech));
        }

        // 超过最后一级的编码在两条解码路径上都会被拒绝：来自更新构建的载荷会显式失败，
        // 而不是被误认为较旧的阶梯。
        let past_the_end = u8::try_from(TechNode::COUNT).expect("eight rungs fit in a u8");
        assert_eq!(TechNode::from_code(past_the_end), None);
        assert_eq!(TechNode::from_code(u8::MAX), None);
        assert_eq!(TechNode::from_text("steamPower"), None);
        assert_eq!(TechNode::from_text("SteamPower"), None);
    }

    #[test]
    fn the_text_names_are_frozen_and_unique() {
        let actual: Vec<&str> = TechNode::ALL.iter().map(|tech| tech.as_str()).collect();
        assert_eq!(
            actual,
            FROZEN_TEXT.to_vec(),
            "the human-readable text names are part of the wire format"
        );

        let unique: BTreeSet<&str> = TechNode::ALL.iter().map(|tech| tech.as_str()).collect();
        assert_eq!(unique.len(), TechNode::COUNT, "two rungs share a text name");
    }

    #[test]
    fn the_ladder_is_prefix_closed_and_walks_from_bottom_to_top() {
        for (position, tech) in TechNode::ALL.iter().enumerate() {
            assert_eq!(tech.prerequisites().len(), position);
            assert_eq!(tech.prerequisites(), &TechNode::ALL[..position]);
        }
        assert_eq!(TechNode::Fire.prerequisites(), &[]);

        let mut walked = vec![TechNode::Fire];
        while let Some(next) = walked.last().copied().and_then(TechNode::next) {
            walked.push(next);
        }
        assert_eq!(walked, TechNode::ALL.to_vec());
        assert_eq!(TechNode::Spaceflight.next(), None);
    }

    #[test]
    fn the_default_is_the_first_rung() {
        assert_eq!(TechNode::default(), TechNode::Fire);
        assert_eq!(TechNode::ALL.first().copied(), Some(TechNode::default()));
    }
}
