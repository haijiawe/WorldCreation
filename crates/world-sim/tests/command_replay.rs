//! 跨进程命令重放（OPEN-48）：命令信封是输入事实，另一个会话注入后重新裁决，
//! 必须复现同一份历史。
//!
//! 这里刻意用两次保存造出「基线 → 命令 → 目标」的窗口：只加载最新保存再
//! `replay_to` 会一个 tick 都不比较（`replay_to` 只比本进程推进过的 tick），
//! 那种测试恒真、证明不了任何事。

mod common;

use common::in_memory_sink::InMemorySink;
use common::{being_id, registry, sample_state};
use world_domain::{
    CommandEnvelope, CommandId, KindId, Money, Payload, Source, Tick, TreasuryGrantPayload,
};
use world_sim::command::{CommandOutcome, DUPLICATE_COMMAND};
use world_sim::{Fingerprint, WorldSession};

const SEED: u64 = 7;

/// 一条针对夹具中第一个 being 的 `treasury_grant` 命令信封。
///
/// 不用 `order_being`：夹具里的 being 会被认知系统自然改成 `Idle`，命令效果
/// 与"没有命令"重放出来的状态相同，"没有历史也必须分叉"的反证就会恒真。
/// 国库拨款改的是钱与事件，系统不会自发复现。
fn grant_envelope(session: &WorldSession<InMemorySink>, generation: u64) -> CommandEnvelope {
    let meta = &session.world().meta;
    CommandEnvelope::new(
        CommandId::new(format!("cmd-grant-{generation}")).expect("命令 id"),
        meta.world_id,
        meta.revision,
        meta.tick,
        Source::User,
        KindId::new(world_domain::COMMAND_KIND_TREASURY_GRANT).expect("命令种类"),
        Payload::new(TreasuryGrantPayload::new(being_id(0), 100).to_bytes()),
    )
}

/// 一个已经保存过基线、提交了一条命令、又推进到目标 tick 的世界。
fn live_world() -> (
    InMemorySink,
    u64,
    u32,
    u64,
    Vec<CommandEnvelope>,
    Fingerprint,
) {
    let sink = InMemorySink::new();
    let mut state = sample_state(SEED);
    // 夹具国库默认是空的；拨款命令需要有钱可拨。
    state.polity.treasury = Money::new(1_000);
    let mut live = WorldSession::new(state, registry(), sink.clone());
    live.start().expect("启动");
    let baseline = live.save().expect("保存基线");
    let envelope = grant_envelope(&live, baseline.generation);
    let outcome = live.submit_command(envelope).expect("提交命令");
    assert!(
        matches!(outcome, CommandOutcome::Accepted { .. }),
        "国库有一千文，拨款命令应被接受"
    );
    live.advance(5).expect("推进到目标");
    let target = live.save().expect("保存目标");
    let recorded = Fingerprint::of(live.world());
    assert_eq!(
        target.snapshot.payload_hash,
        recorded.get(),
        "目标代保存的哈希必须等于当时的世界"
    );
    (
        sink,
        baseline.generation,
        u32::try_from(target.tick.get()).expect("目标 tick 落在 u32 内"),
        target.generation,
        live.command_history().to_vec(),
        recorded,
    )
}

#[test]
fn injecting_the_persisted_history_reproduces_the_recorded_state() {
    let (sink, baseline_generation, target_tick, target_generation, history, recorded) =
        live_world();
    assert_eq!(history.len(), 1, "命令历史应只含提交过的那一条");

    let mut fresh =
        WorldSession::open(history[0].world_id(), registry(), sink.clone()).expect("打开世界");
    fresh
        .load_generation(baseline_generation)
        .expect("加载基线");
    fresh.attach_command_history(history);
    fresh.start().expect("启动");
    fresh.advance(target_tick).expect("重跑窗口");
    let report = fresh
        .replay_to(Tick::new(u64::from(target_tick)))
        .expect("重放");
    assert_eq!(report.first_divergence, None);
    assert_eq!(u64::from(report.ticks_compared), u64::from(target_tick));
    // 重放终点就是目标代保存的规范状态：同一份输入、同一份哈希。
    assert_eq!(report.final_hash, recorded);
    assert_eq!(report.final_revision, fresh.world().meta.revision);
    assert!(target_generation > baseline_generation);
}

#[test]
fn a_reopened_session_refuses_a_command_id_that_is_already_in_its_history() {
    let (sink, _, _, target_generation, history, _) = live_world();
    let world_id = history[0].world_id();

    let mut refused = WorldSession::open(world_id, registry(), sink.clone()).expect("打开世界");
    refused
        .load_generation(target_generation)
        .expect("加载目标代");
    refused.attach_command_history(history.clone());
    refused.start().expect("启动");
    let before = Fingerprint::of(refused.world());
    let outcome = refused
        .submit_command(history[0].clone())
        .expect("重复 id 仍是一个可回答的结果");
    match outcome {
        CommandOutcome::Rejected { code, .. } => {
            assert_eq!(code, DUPLICATE_COMMAND);
        }
        other => panic!("重复 id 必须被拒绝，实际 {other:?}"),
    }
    assert_eq!(
        Fingerprint::of(refused.world()),
        before,
        "拒绝重复命令不能改世界"
    );
    assert_eq!(
        refused.command_history().len(),
        1,
        "拒绝重复命令不能把同一条信封再记一遍"
    );
    assert_eq!(refused.commands_rejected(), 0, "重复不是一次新裁决");

    refused.advance(1).expect("拒绝之后仍能推进");
    let refused_hash = Fingerprint::of(refused.world());

    // 对照：同一目标代、同一份历史，不提交重复命令，推进同样一个 tick。
    let mut control = WorldSession::open(world_id, registry(), sink).expect("打开对照世界");
    control
        .load_generation(target_generation)
        .expect("加载对照目标代");
    control.attach_command_history(history);
    control.start().expect("启动对照");
    control.advance(1).expect("对照推进");
    assert_eq!(
        refused_hash,
        Fingerprint::of(control.world()),
        "重复命令若没有被拒绝，推进会与对照分叉"
    );
}

#[test]
fn without_the_history_the_same_save_diverges() {
    let (sink, baseline_generation, target_tick, _, _, recorded) = live_world();
    let world_id = sample_state(SEED).meta.world_id;

    let mut bare = WorldSession::open(world_id, registry(), sink).expect("打开世界");
    bare.load_generation(baseline_generation).expect("加载基线");
    bare.start().expect("启动");
    bare.advance(target_tick).expect("重跑窗口");
    // `replay_to` 只把会话与自己记录的轨迹相比，单独用它证明不了跨进程一致性；
    // 这里的证据是：从同一份基线重跑，没有命令历史就到不了记录下来的那个状态。
    let bare_hash = Fingerprint::of(bare.world());
    assert_ne!(
        bare_hash, recorded,
        "没有命令历史时重跑必须与记录状态不同，否则这条测试证明不了任何事"
    );
}
