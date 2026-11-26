//! The minimal world view a model is allowed to see.
//!
//! # Why this module exists
//!
//! A model is asked one question per being: *what does this being try to do now?*
//! Answering it needs a handful of facts, not the world. This module is the single
//! place that decides which facts those are, so "the whole world is never sent to a
//! model" is a property of one small struct instead of a promise repeated at every
//! call site.
//!
//! # Boundary
//!
//! * Nothing here reads state: the caller (the simulation host, through `app-api`)
//!   fills a [`ContextView`] in. This crate cannot name `WorldState`, because the
//!   dependency rules forbid `world-ai -> world-sim`.
//! * Nothing here blocks on a future, spawns a thread or touches a clock. [`ContextView::to_request`]
//!   *describes* a request; performing it is `app-api`'s job through `model-client`.
//! * Only names, counters and the logical tick are exposed. Internal entity
//!   identifiers stay inside the process: a model that cannot name an entity cannot
//!   be asked to act on one it was never shown.
//!
//! # Two fingerprints, two jobs
//!
//! [`ContextBeingView::fingerprint`] hashes **the summary the model saw**. It is a
//! diagnostic: a rename alone changes it, so it cannot answer "is this still the
//! same physical subject?".
//!
//! The envelope's `context_hash` therefore never comes from it. It comes from
//! [`ContextView::subject_state_hash`]: the causal fingerprint of the subject's
//! physical record, computed by the simulation (its `subject_fingerprint`) and
//! passed in by the caller. The simulation recomputes that fingerprint when the
//! proposal lands and refuses the proposal as stale when the bytes differ, so a
//! value derived from this crate's own view can never be accepted. This crate is
//! state-blind by design and must not invent one.

use std::collections::BTreeMap;

use model_client::{ChatMessage, ChatRole, ModelRequest, Sampling};
use serde::Serialize;
use world_domain::{BeingIntent, EntityId, PROPOSAL_KIND_BEING_ACTION, Tick, WorldId};

/// Hard cap on generated tokens for one proposal reply.
///
/// A proposal is a single JSON object with a single field, so a reply that needs
/// more than this is not answering the question. Kept small on purpose: the reply
/// is parsed and discarded, never shown to a player.
pub const PROPOSAL_MAX_TOKENS: u32 = 64;

/// The facts about one being that a model is allowed to see.
///
/// Field order is the hash input of [`Self::fingerprint`]: append only.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ContextBeingView {
    /// The being this context is about.
    ///
    /// Never rendered into a prompt; it is here so the caller can key its own
    /// bookkeeping and so the fingerprint identifies the subject.
    pub being_id: EntityId,
    /// The being's display name, as the world shows it to a player.
    pub name: String,
    /// The display name of the place the being stands in.
    pub location_name: String,
    /// Hunger in basis points (`0` = fed, `10_000` = starving).
    pub hunger_bp: i32,
    /// Energy in basis points (`0` = exhausted, `10_000` = fresh).
    pub energy_bp: i32,
    /// Whether the being is alive. A dead being gets no request at all; the field
    /// exists so a stale context cannot be mistaken for a live one.
    pub alive: bool,
    /// Local hour of day, `0..=23`.
    pub hour: u8,
    /// Day of the year, `1..=366`.
    pub day_of_year: u16,
    /// How many other beings share the location, saturating.
    pub nearby_beings: u8,
}

impl ContextBeingView {
    /// Hash of exactly the summary a model is shown about the subject.
    ///
    /// `blake3(postcard(self))`, a diagnostic of *the input the decision was made
    /// from*: a rename or a neighbour-count change moves it. It is **not** the value
    /// stored in `ProposalEnvelope::context_hash`, and it must never be used as one:
    /// that value is [`ContextView::subject_state_hash`], the simulation's causal
    /// fingerprint of the subject's physical record. The simulation recomputes its
    /// own fingerprint when the proposal lands and rejects anything else as stale;
    /// see the module docs.
    ///
    /// Two views that differ in the display name, the location name, hunger,
    /// energy, liveness, hour, day or the neighbour count hash differently. Nothing
    /// about the surrounding [`ContextView`] — its legal intents, its revision or
    /// its world — is part of this hash: it is the *subject's* summary, not the
    /// prompt's.
    #[must_use]
    pub fn fingerprint(&self) -> [u8; 32] {
        let bytes =
            postcard::to_allocvec(self).expect("a context being view is always postcard-encodable");
        *blake3::hash(&bytes).as_bytes()
    }
}

/// The serialized form of [`ContextView`] used as hash input.
///
/// `BeingIntent` is a `world-domain` closed enum without a `serde` impl (that
/// crate deliberately carries no serializer for it beyond the frozen payload). The
/// mirror keeps the hash stable and explicit: world, tick, revision, the subject
/// summary, then the legal intents **in the order the caller gave them**, because
/// that order is part of the prompt the model sees.
#[derive(Serialize)]
struct ContextViewWire<'a> {
    world_id: WorldId,
    tick: Tick,
    revision: u64,
    subject: &'a ContextBeingView,
    legal_intents: Vec<u8>,
}

/// Everything one model request is built from.
///
/// Built by the caller; consumed by [`Self::to_request`] and, for fallback
/// decisions, by [`crate::fallback`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContextView {
    /// The world the request is about.
    pub world_id: WorldId,
    /// The logical tick the context was snapshotted at.
    pub tick: Tick,
    /// The world revision the snapshot came from, for logs and correlation.
    pub revision: u64,
    /// The causal fingerprint of the subject's physical record, computed by the
    /// simulation (its `subject_fingerprint`) and passed in by the caller.
    ///
    /// This crate must never derive it from its own view, because the simulation
    /// recomputes it at landing time and refuses the proposal when the bytes
    /// differ. A view-derived hash therefore can never be accepted.
    pub subject_state_hash: [u8; 32],
    /// The subject being's summary.
    pub subject: ContextBeingView,
    /// The only intents the model may answer with this tick.
    ///
    /// The contract leaves this to the caller so a later version can narrow the
    /// set by state (for example: a sleeping being may not `move`) without
    /// changing this crate. A reply naming an intent outside this list is
    /// rejected, never coerced.
    pub legal_intents: Vec<BeingIntent>,
}

impl ContextView {
    /// Hash of the whole view, including the legal intent list.
    ///
    /// `blake3(postcard(mirror(self)))`. Used to correlate a prompt with its audit
    /// log. [`Self::subject_state_hash`] is deliberately not mixed in: it is not part
    /// of the prompt. The proposal envelope carries that field instead, because it is
    /// the simulation's causal fingerprint; see the module docs for why the two are
    /// not the same value.
    #[must_use]
    pub fn context_hash(&self) -> [u8; 32] {
        let wire = ContextViewWire {
            world_id: self.world_id,
            tick: self.tick,
            revision: self.revision,
            subject: &self.subject,
            legal_intents: self
                .legal_intents
                .iter()
                .map(|intent| intent.code())
                .collect(),
        };
        let bytes =
            postcard::to_allocvec(&wire).expect("a context view is always postcard-encodable");
        *blake3::hash(&bytes).as_bytes()
    }

    /// Whether `intent` is one the model was allowed to answer with here.
    #[must_use]
    pub fn allows_intent(&self, intent: BeingIntent) -> bool {
        self.legal_intents.contains(&intent)
    }

    /// The allowed intents as their wire spellings, in the caller's order, without
    /// duplicates.
    ///
    /// This is what goes into the prompt, so the model is told the exact closed set
    /// it may choose from rather than having to guess.
    #[must_use]
    pub fn allowed_intent_names(&self) -> Vec<&'static str> {
        let mut names: Vec<&'static str> = Vec::with_capacity(self.legal_intents.len());
        for intent in &self.legal_intents {
            let name = intent.as_str();
            if !names.contains(&name) {
                names.push(name);
            }
        }
        names
    }

    /// The conversation to send: one standing instruction, one state description.
    ///
    /// Deterministic: the same view always produces byte-identical prompts. String
    /// fields are JSON-escaped, so a name containing a quote cannot escape into the
    /// instruction text.
    #[must_use]
    pub fn to_messages(&self) -> Vec<ChatMessage> {
        vec![
            ChatMessage {
                role: ChatRole::System,
                content: self.system_prompt(),
            },
            ChatMessage {
                role: ChatRole::User,
                content: self.user_prompt(),
            },
        ]
    }

    /// The inference request for this view.
    ///
    /// `request_id` is the caller's correlation key and is echoed back by the
    /// backend, which is what lets [`crate::proposal`] attribute a reply to a plan.
    /// No structured-output field is set: the second supported provider cannot
    /// honour a response format, so the reply is validated after the fact instead
    /// of constrained during decoding.
    #[must_use]
    pub fn to_request(
        &self,
        request_id: &str,
        model: &str,
        timeout_ms: u64,
        priority: u8,
    ) -> ModelRequest {
        let mut metadata = BTreeMap::new();
        metadata.insert("world_id".to_owned(), self.world_id.to_hex());
        metadata.insert("tick".to_owned(), self.tick.get().to_string());
        metadata.insert("subject_id".to_owned(), self.subject.being_id.to_base32());
        metadata.insert(
            "context_hash".to_owned(),
            blake3::Hash::from(self.context_hash()).to_hex().to_string(),
        );
        metadata.insert(
            "proposal_kind".to_owned(),
            PROPOSAL_KIND_BEING_ACTION.to_owned(),
        );

        ModelRequest {
            request_id: request_id.to_owned(),
            model: model.to_owned(),
            messages: self.to_messages(),
            sampling: Sampling::greedy(PROPOSAL_MAX_TOKENS),
            json_schema: None,
            timeout_ms,
            priority,
            metadata,
        }
    }

    /// The standing instruction, including the exact allowed intent spellings.
    fn system_prompt(&self) -> String {
        let names = self.allowed_intent_names();
        let allowed = if names.is_empty() {
            "none (no action is currently allowed)".to_owned()
        } else {
            names.join(", ")
        };
        format!(
            "You are the mind of a being in a simulated world. Decide what the being tries to do \
             this tick.\n\
             Reply with exactly one JSON object and nothing else: {{\"intent\": \"<intent>\"}}.\n\
             Allowed intents, spelled exactly: {allowed}.\n\
             Do not add other fields, explanations, code fences or trailing text."
        )
    }

    /// The state description. Contains no internal entity identifiers.
    fn user_prompt(&self) -> String {
        let state = serde_json::json!({
            "tick": self.tick.get(),
            "hour": self.subject.hour,
            "day_of_year": self.subject.day_of_year,
            "nearby_beings": self.subject.nearby_beings,
            "allowed_intents": self.allowed_intent_names(),
            "being": {
                "name": self.subject.name,
                "location": self.subject.location_name,
                "hunger_bp": self.subject.hunger_bp,
                "energy_bp": self.subject.energy_bp,
                "alive": self.subject.alive,
            },
        });
        format!(
            "The world around the being right now:\n{state}\n\
             Answer with one JSON object holding a single \"intent\" field."
        )
    }
}
