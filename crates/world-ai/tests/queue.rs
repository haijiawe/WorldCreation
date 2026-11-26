//! Tests for [`world_ai::queue`]: which requests are admitted, which are dropped,
//! and what the counters say afterwards.
//!
//! Covers contract §4.5 requirement 8 (five independent drop reasons, in-flight
//! accounting, `last_latency_ms` sourced from the backend) and the settings
//! defaults that the rest of the system reads.

mod common;

use common::{being, context, response};
use world_ai::queue::{
    AiCounters, AiQueue, AiQueueEvent, AiQueueSettings, QueueDropReason, RequestKey,
};
use world_ai::status::AiMode;
use world_domain::Tick;

/// An enabled queue with default limits.
fn enabled_queue() -> AiQueue {
    AiQueue::new(AiQueueSettings {
        enabled: true,
        ..AiQueueSettings::default()
    })
}

/// A context about a different being, so plans do not collide on their key.
fn context_for(counter: u128) -> world_ai::context::ContextView {
    let mut view = context();
    view.subject.being_id = being(counter);
    view
}

#[test]
fn settings_defaults_match_the_contract() {
    let settings = AiQueueSettings::default();
    assert!(!settings.enabled, "a host must opt in explicitly");
    assert_eq!(settings.max_in_flight, 2);
    assert_eq!(settings.max_requests_per_tick, 8);
    assert_eq!(settings.max_requests_per_world_day, 240);
    assert_eq!(settings.max_queue_depth, 64);
    assert_eq!(settings.request_timeout_ms, 20_000);
    assert_eq!(settings.expiry_ticks, 60);
}

#[test]
fn disabled_queue_drops_with_not_enabled() {
    let mut queue = AiQueue::new(AiQueueSettings::default());
    let planned = queue.plan_tick(&context(), "being_action", 1);
    assert!(planned.is_empty());
    let counters = queue.counters();
    assert_eq!(counters.dropped, 1);
    assert_eq!(counters.queued, 0);
    match &queue.events()[0] {
        AiQueueEvent::Dropped { reason, .. } => {
            assert_eq!(*reason, QueueDropReason::NotEnabled);
        }
        other => panic!("expected a drop event, got {other:?}"),
    }
}

#[test]
fn duplicate_in_flight_is_dropped() {
    let mut queue = enabled_queue();
    let planned = queue.plan_tick(&context(), "being_action", 1);
    assert_eq!(planned.len(), 1);
    queue.on_started(&planned[0].request_id);

    let again = queue.plan_tick(&context(), "being_action", 1);
    assert!(again.is_empty(), "one subject gets one pending decision");
    assert_eq!(queue.counters().dropped, 1);
    assert_eq!(
        drop_reasons(&queue),
        vec![QueueDropReason::DuplicateInFlight]
    );
}

#[test]
fn duplicate_queued_but_not_yet_started_is_also_dropped() {
    let mut queue = enabled_queue();
    assert_eq!(queue.plan_tick(&context(), "being_action", 1).len(), 1);
    // Same tick, same subject, nothing started yet: still a duplicate.
    assert!(queue.plan_tick(&context(), "being_action", 1).is_empty());
    assert_eq!(
        drop_reasons(&queue),
        vec![QueueDropReason::DuplicateInFlight]
    );
}

#[test]
fn a_different_kind_is_not_a_duplicate() {
    let mut queue = enabled_queue();
    assert_eq!(queue.plan_tick(&context(), "being_action", 1).len(), 1);
    assert_eq!(
        queue.plan_tick(&context(), "other_kind", 1).len(),
        1,
        "deduplication keys on (world, subject, kind)"
    );
}

#[test]
fn per_tick_budget_exhausts() {
    let settings = AiQueueSettings {
        enabled: true,
        max_requests_per_tick: 2,
        ..AiQueueSettings::default()
    };
    let mut queue = AiQueue::new(settings);

    assert_eq!(queue.plan_tick(&context_for(1), "being_action", 1).len(), 1);
    assert_eq!(queue.plan_tick(&context_for(2), "being_action", 1).len(), 1);
    assert!(
        queue
            .plan_tick(&context_for(3), "being_action", 1)
            .is_empty()
    );
    assert_eq!(
        drop_reasons(&queue),
        vec![QueueDropReason::PerTickBudgetExhausted]
    );
}

#[test]
fn a_new_tick_refills_the_per_tick_budget() {
    let settings = AiQueueSettings {
        enabled: true,
        max_requests_per_tick: 1,
        ..AiQueueSettings::default()
    };
    let mut queue = AiQueue::new(settings);

    assert_eq!(queue.plan_tick(&context_for(1), "being_action", 1).len(), 1);
    assert!(
        queue
            .plan_tick(&context_for(2), "being_action", 1)
            .is_empty()
    );

    let mut next_tick = context_for(2);
    next_tick.tick = Tick::new(8);
    assert_eq!(
        queue.plan_tick(&next_tick, "being_action", 1).len(),
        1,
        "a new tick has a fresh per-tick budget"
    );
}

#[test]
fn world_day_budget_exhausts() {
    let settings = AiQueueSettings {
        enabled: true,
        max_requests_per_world_day: 2,
        ..AiQueueSettings::default()
    };
    let mut queue = AiQueue::new(settings);

    assert_eq!(queue.plan_tick(&context_for(1), "being_action", 5).len(), 1);
    assert_eq!(queue.plan_tick(&context_for(2), "being_action", 5).len(), 1);
    assert!(
        queue
            .plan_tick(&context_for(3), "being_action", 5)
            .is_empty()
    );
    assert_eq!(
        drop_reasons(&queue),
        vec![QueueDropReason::WorldDayBudgetExhausted]
    );
}

#[test]
fn a_new_world_day_refills_the_daily_budget() {
    let settings = AiQueueSettings {
        enabled: true,
        max_requests_per_world_day: 1,
        ..AiQueueSettings::default()
    };
    let mut queue = AiQueue::new(settings);

    assert_eq!(queue.plan_tick(&context_for(1), "being_action", 5).len(), 1);
    assert!(
        queue
            .plan_tick(&context_for(2), "being_action", 5)
            .is_empty()
    );

    let mut next_day = context_for(2);
    next_day.tick = Tick::new(100);
    assert_eq!(queue.plan_tick(&next_day, "being_action", 6).len(), 1);
}

#[test]
fn queue_full_drops() {
    let settings = AiQueueSettings {
        enabled: true,
        max_queue_depth: 1,
        ..AiQueueSettings::default()
    };
    let mut queue = AiQueue::new(settings);

    assert_eq!(queue.plan_tick(&context_for(1), "being_action", 1).len(), 1);
    assert!(
        queue
            .plan_tick(&context_for(2), "being_action", 1)
            .is_empty()
    );
    assert_eq!(drop_reasons(&queue), vec![QueueDropReason::QueueFull]);
}

#[test]
fn in_flight_requests_also_occupy_depth() {
    let settings = AiQueueSettings {
        enabled: true,
        max_queue_depth: 1,
        ..AiQueueSettings::default()
    };
    let mut queue = AiQueue::new(settings);

    let planned = queue.plan_tick(&context_for(1), "being_action", 1);
    queue.on_started(&planned[0].request_id);
    assert!(
        queue
            .plan_tick(&context_for(2), "being_action", 1)
            .is_empty()
    );
    assert_eq!(drop_reasons(&queue), vec![QueueDropReason::QueueFull]);
}

#[test]
fn of_started_and_finished_move_the_gauges() {
    let mut queue = enabled_queue();
    let planned = queue.plan_tick(&context(), "being_action", 1);
    let request_id = planned[0].request_id.as_str();
    assert_eq!(queue.counters().queued, 1);
    assert_eq!(queue.counters().in_flight, 0);

    queue.on_started(request_id);
    assert_eq!(queue.counters().queued, 0);
    assert_eq!(queue.counters().in_flight, 1);
    assert!(!queue.can_start() || queue.settings().max_in_flight > 1);

    queue.on_finished(request_id);
    assert_eq!(queue.counters().in_flight, 0, "in flight returns to zero");
    assert_eq!(queue.counters().queued, 0);
}

#[test]
fn on_started_ignores_unknown_ids() {
    let mut queue = enabled_queue();
    queue.on_started("no-such-request");
    assert_eq!(queue.counters().in_flight, 0);
    assert!(queue.events().is_empty());
}

#[test]
fn can_start_honours_max_in_flight() {
    let settings = AiQueueSettings {
        enabled: true,
        max_in_flight: 1,
        ..AiQueueSettings::default()
    };
    let mut queue = AiQueue::new(settings);
    assert!(queue.can_start());

    let planned = queue.plan_tick(&context(), "being_action", 1);
    queue.on_started(&planned[0].request_id);
    assert!(!queue.can_start(), "the transport is already busy");

    queue.on_finished(&planned[0].request_id);
    assert!(queue.can_start());
}

#[test]
fn counters_increment_once_per_event() {
    let mut queue = enabled_queue();
    assert_eq!(queue.counters(), AiCounters::default());

    let planned = queue.plan_tick(&context(), "being_action", 1);
    assert_eq!(queue.counters().queued, 1);

    queue.on_started(&planned[0].request_id);
    assert_eq!(queue.counters().in_flight, 1);

    queue.record_model_response(&planned[0].request_id, &response("{\"intent\":\"idle\"}"));
    assert_eq!(queue.counters().in_flight, 0);

    queue.record_accepted();
    assert_eq!(queue.counters().accepted, 1);
    queue.record_rejected();
    assert_eq!(queue.counters().rejected, 1);
    queue.record_expired();
    assert_eq!(queue.counters().expired, 1);

    // A drop increments only `dropped`.
    let mut disabled = AiQueue::new(AiQueueSettings::default());
    let _ = disabled.plan_tick(&context(), "being_action", 1);
    assert_eq!(disabled.counters().dropped, 1);
    assert_eq!(disabled.counters().accepted, 0);
    assert_eq!(disabled.counters().queued, 0);
}

#[test]
fn last_latency_comes_from_the_backend_response() {
    let mut queue = enabled_queue();
    let planned = queue.plan_tick(&context(), "being_action", 1);
    let request_id = planned[0].request_id.clone();
    queue.on_started(&request_id);

    assert_eq!(
        queue.counters().last_latency_ms,
        None,
        "nothing has been measured yet, and this crate has no clock to measure with"
    );

    let mut reply = response("{\"intent\":\"idle\"}");
    reply.latency.total_ms = 4_242;
    queue.record_model_response(&request_id, &reply);
    assert_eq!(queue.counters().last_latency_ms, Some(4_242));
    assert_eq!(queue.counters().in_flight, 0);
}

#[test]
fn on_finished_alone_never_invents_a_latency() {
    let mut queue = enabled_queue();
    let planned = queue.plan_tick(&context(), "being_action", 1);
    queue.on_started(&planned[0].request_id);
    queue.on_finished(&planned[0].request_id);
    assert_eq!(queue.counters().last_latency_ms, None);
}

#[test]
fn failed_requests_clear_the_gauge_and_set_the_error() {
    let mut queue = enabled_queue();
    let planned = queue.plan_tick(&context(), "being_action", 1);
    let request_id = planned[0].request_id.clone();
    queue.on_started(&request_id);

    queue.on_failed(&request_id, "MODEL_TIMEOUT");
    assert_eq!(queue.counters().in_flight, 0);
    assert_eq!(queue.last_error(), Some("MODEL_TIMEOUT"));
    assert_eq!(queue.consecutive_failures(), 1);

    // A finished round trip is evidence the sidecar talks again.
    let mut next = context_for(2);
    next.tick = Tick::new(9);
    let planned = queue.plan_tick(&next, "being_action", 1);
    queue.on_started(&planned[0].request_id);
    queue.on_finished(&planned[0].request_id);
    assert_eq!(queue.consecutive_failures(), 0);
}

#[test]
fn request_ids_are_deterministic_across_identical_queues() {
    let mut first = enabled_queue();
    let mut second = enabled_queue();
    first.plan_tick(&context_for(1), "being_action", 1);
    second.plan_tick(&context_for(1), "being_action", 1);
    let first_ids: Vec<String> = first
        .events()
        .iter()
        .filter_map(|event| event.request_id().map(ToOwned::to_owned))
        .collect();
    let second_ids: Vec<String> = second
        .events()
        .iter()
        .filter_map(|event| event.request_id().map(ToOwned::to_owned))
        .collect();
    assert_eq!(first_ids, second_ids);
    assert!(!first_ids.is_empty());
}

#[test]
fn submitted_events_carry_the_key_they_deduplicate_on() {
    let mut queue = enabled_queue();
    let view = context();
    let planned = queue.plan_tick(&view, "being_action", 1);
    match &queue.events()[0] {
        AiQueueEvent::Submitted { key, request_id } => {
            assert_eq!(*key, planned[0].key);
            assert_eq!(
                key,
                &RequestKey::being_action(view.world_id, view.subject.being_id)
            );
            assert_eq!(key.kind, "being_action");
            assert_eq!(request_id, &planned[0].request_id);
        }
        other => panic!("expected a submission, got {other:?}"),
    }
}

#[test]
fn drain_events_empties_the_buffer() {
    let mut queue = enabled_queue();
    queue.plan_tick(&context(), "being_action", 1);
    assert_eq!(queue.drain_events().len(), 1);
    assert!(queue.events().is_empty());
    assert!(queue.drain_events().is_empty());
}

#[test]
fn enabling_a_zero_limited_queue_is_refused() {
    let settings = AiQueueSettings {
        max_queue_depth: 0,
        ..AiQueueSettings::default()
    };
    let mut queue = AiQueue::new(settings);
    let error = queue
        .set_enabled(true)
        .expect_err("a zero depth is not a policy");
    assert_eq!(
        error,
        world_ai::queue::AiQueueError::ZeroLimit {
            field: "max_queue_depth"
        }
    );
    assert!(
        !queue.settings().enabled,
        "the failed enable changed nothing"
    );
}

#[test]
fn disabling_always_succeeds() {
    let mut queue = enabled_queue();
    assert!(queue.set_enabled(false).is_ok());
    assert!(!queue.settings().enabled);
}

#[test]
fn every_drop_reason_has_a_distinct_name() {
    let names: Vec<&str> = QueueDropReason::ALL
        .iter()
        .map(|reason| reason.as_str())
        .collect();
    let mut sorted = names.clone();
    sorted.sort_unstable();
    sorted.dedup();
    assert_eq!(sorted.len(), names.len());
    assert_eq!(QueueDropReason::ALL.len(), 5);
}

#[test]
fn snapshot_reports_the_queue_state() {
    let mut queue = enabled_queue();
    assert_eq!(queue.snapshot(Some("mock-model")).mode, AiMode::Ready);
    assert_eq!(queue.snapshot(None).mode, AiMode::NoModel);

    let planned = queue.plan_tick(&context(), "being_action", 1);
    queue.on_failed(&planned[0].request_id, "MODEL_TIMEOUT");
    let snapshot = queue.snapshot(Some("mock-model"));
    assert_eq!(snapshot.mode, AiMode::Degraded);
    assert_eq!(snapshot.last_error.as_deref(), Some("MODEL_TIMEOUT"));
    assert_eq!(snapshot.dropped, 0);
}

/// The drop reasons recorded so far, in order.
fn drop_reasons(queue: &AiQueue) -> Vec<QueueDropReason> {
    queue
        .events()
        .iter()
        .filter_map(|event| match event {
            AiQueueEvent::Dropped { reason, .. } => Some(*reason),
            _ => None,
        })
        .collect()
}
