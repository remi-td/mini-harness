//! One decision loop. Session 1 supplies a tiny fake effect. The ordinary
//! workspace and retained-package paths supply their own checks to the same loop.
use crate::{
    computer::Computer,
    context::{build_messages, ContextConfig},
    model::{Model, ModelError},
    resources::ResourceUsage,
    store::{feedback, replay_session, JsonlStore, StoreError},
    tools::{Capability, ToolRegistry, ToolSpec},
    types::{
        AcceptanceCriteria, Decision, Event, EventKind, RunStatus, Session, Turn, Verification,
    },
};
use serde_json::{json, Value};
use std::{
    collections::HashSet,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

pub(crate) fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis() as u64
}

/// Only inference holds a slot. In particular a parent waiting in join
/// never holds a slot that its child needs to finish.
#[derive(Clone, Default)]
pub(crate) struct Control {
    pub cancel: Arc<AtomicBool>,
    ancestors: Vec<Arc<AtomicBool>>,
    active: Arc<Mutex<usize>>,
    resources: Arc<Mutex<ResourceUsage>>,
}

impl Control {
    pub fn child(&self) -> Self {
        let mut next = self.clone();
        next.ancestors.push(self.cancel.clone());
        next.cancel = Arc::default();
        next
    }

    pub fn stopped(&self, session: &Session) -> bool {
        self.cancel.load(Ordering::Relaxed)
            || self.ancestors.iter().any(|a| a.load(Ordering::Relaxed))
            || session.remaining().is_zero()
    }

    fn acquire(&self, s: &Session) -> Option<Slot<'_>> {
        while !self.stopped(s) {
            {
                let mut n = self.active.lock().ok()?;
                if *n < 4 {
                    *n += 1;
                    return Some(Slot(&self.active));
                }
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        None
    }
}
struct Slot<'a>(&'a Mutex<usize>);
impl Drop for Slot<'_> {
    fn drop(&mut self) {
        if let Ok(mut n) = self.0.lock() {
            *n -= 1;
        }
    }
}

impl Session {
    pub(crate) fn remaining(&self) -> Duration {
        Duration::from_millis(self.deadline_ms.unwrap_or_default().saturating_sub(now_ms()))
    }
}

/// A journal is optional only for the in-memory teaching loop.
pub(crate) struct Driver<'a> {
    pub tools: &'a [ToolSpec],
    pub context: &'a ContextConfig,
    pub store: Option<&'a mut JsonlStore>,
    pub control: &'a Control,
    pub authority: Value,
}

impl Driver<'_> {
    fn record(
        &mut self,
        s: &mut Session,
        kind: EventKind,
        payload: Value,
    ) -> Result<(), StoreError> {
        let event = Event { id: s.events.len() as u64 + 1, timestamp_ms: now_ms(), kind, payload };
        if let Some(store) = &mut self.store {
            store.append(&event)?;
        }
        s.events.push(event);
        Ok(())
    }

    pub fn run(
        mut self,
        s: &mut Session,
        model: &mut dyn Model,
        mut respond: impl FnMut(&mut Session, &mut dyn Model, &Decision) -> Result<String, String>,
    ) -> RunStatus {
        if let Err(error) = s.resource_limits.validate() {
            eprintln!("Session {} stopped: {error}", s.id);
            s.status = RunStatus::Failed;
            s.termination_reason = Some(error);
            return s.status;
        }
        if let Err(e) = self.drive(s, model, &mut respond) {
            eprintln!("Session {} stopped: {e}", s.id);
            s.status = RunStatus::Failed;
            s.resources = self.control.resources.lock().expect("resource lock").clone();
            s.termination_reason = Some(e.to_string());
        }
        s.status
    }

    fn drive(
        &mut self,
        s: &mut Session,
        model: &mut dyn Model,
        respond: &mut impl FnMut(&mut Session, &mut dyn Model, &Decision) -> Result<String, String>,
    ) -> Result<(), StoreError> {
        use EventKind as E;
        // Never trust mutable fields supplied alongside a replayed journal.
        let events = match &self.store {
            Some(store) => JsonlStore::read_events(store.path())?,
            None => Vec::new(),
        };
        let identity = model.identity();
        if s.status != RunStatus::Running
            || events != s.events
            || s.authority.as_ref().is_some_and(|a| a != &self.authority)
            || s.model_id.as_ref().is_some_and(|id| *id != identity)
            || (!events.is_empty() && replay_session(&events)? != *s)
        {
            return Err(StoreError::CorruptLog("session, journal or authority mismatch".into()));
        }
        if self.control.ancestors.is_empty() {
            *self.control.resources.lock().expect("resource lock") = s.resources.clone();
        }
        if events.is_empty() {
            s.authority = Some(self.authority.take());
            s.model_id = Some(identity);
            s.deadline_ms.get_or_insert_with(|| now_ms() + 120_000);
            let mut task = serde_json::to_value(&*s)?;
            task["version"] = json!(2);
            self.record(s, E::Task, task)?;
        }
        model.configure_resources(&s.resource_limits);
        let stopped = "cancelled or deadline expired";
        let reason = loop {
            if self.control.stopped(s) {
                break stopped.to_owned();
            }
            if s.budget.is_exhausted() {
                s.status = RunStatus::BudgetExhausted;
                break if s.budget.current_step >= s.budget.max_steps {
                    "request allocation exhausted".into()
                } else {
                    "failure safeguard exhausted".into()
                };
            }
            let Some(slot) = self.control.acquire(s) else {
                break stopped.into();
            };
            s.resources = self.control.resources.lock().expect("resource lock").clone();
            let mut messages = build_messages(s, self.tools, self.context);
            let remaining = s.remaining().as_millis();
            let elapsed =
                now_ms().saturating_sub(s.events.first().map_or(now_ms(), |e| e.timestamp_ms));
            messages.push(crate::model::Message::text("user", format!(
                "Controller resource status. Request/failure allowance: {:?}. Recorded turns: {}. Shared resources: {:?}. Limits: {:?}. Elapsed session time: {elapsed} ms. Remaining time: {remaining} ms. Remaining token allocation: {:?}. Remaining USD allocation: {:?}. Context estimate uses serialized bytes plus output allowance.",
                s.budget, s.turns.len(), s.resources, s.resource_limits, s.resources.remaining_tokens(&s.resource_limits),
                s.resources.remaining_cost(&s.resource_limits)
            )));
            let tokens = model.request_tokens(&messages, self.tools);
            messages.last_mut().expect("resource status").content.push_str(&format!(
                "\nCurrent request estimate: {tokens} tokens (conservative, not measured)."
            ));
            let tokens = model.request_tokens(&messages, self.tools);
            let reservation = {
                let mut resources = self.control.resources.lock().expect("resource lock");
                match resources.reserve(&s.resource_limits, tokens) {
                    Ok(reservation) => {
                        s.resources = resources.clone();
                        reservation
                    }
                    Err(reason) => {
                        s.status = RunStatus::BudgetExhausted;
                        break reason;
                    }
                }
            };
            s.budget.increment_step();
            let step = s.budget.current_step;
            if let Err(error) = self.record(s, E::ModelRequest, json!({"step":step,"estimated_tokens":tokens,"reserved_usd":s.resource_limits.reserve_usd,"resources":s.resources,"messages":messages,"tools":self.tools})) {
                self.control.resources.lock().expect("resource lock").release_unissued(reservation);
                s.budget.current_step -= 1;
                return Err(error);
            }
            let start = Instant::now();
            let dispatched = !self.control.stopped(s);
            let response = if dispatched {
                model.complete(&messages, self.tools, s.remaining())
            } else {
                Err(ModelError::Configuration("cancelled before dispatch".into()))
            };
            let usage = if dispatched {
                response.as_ref().map(|reply| reply.usage.clone()).unwrap_or_default()
            } else {
                crate::model::Usage {
                    input_tokens: Some(0),
                    output_tokens: Some(0),
                    cached_tokens: Some(0),
                    cost_usd: Some(0.0),
                    ..Default::default()
                }
            };
            {
                let mut resources = self.control.resources.lock().expect("resource lock");
                resources.settle(reservation, &usage);
                if dispatched {
                    resources.dispatched_requests += 1;
                }
                s.resources = resources.clone();
            }
            drop(slot);
            let mut payload = json!(usage);
            payload["elapsed_ms"] = json!(start.elapsed().as_millis());
            payload["step"] = json!(step);
            payload["dispatched"] = json!(dispatched);
            payload["resources"] = json!(s.resources);
            self.record(s, E::Usage, payload)?;
            let response = match response {
                Ok(reply) => reply.decision,
                Err(error) => Err(error),
            };
            if self.control.stopped(s) {
                break stopped.into();
            }
            let start = Instant::now();
            let (decision, kind, id, result) = match response {
                Ok(d) => {
                    self.record(s, E::ModelDecision, json!(d))?;
                    let (kind, id) = match &d {
                        Decision::ToolCall { call_id, .. } => {
                            self.record(s, E::ToolCall, json!({"call_id":call_id}))?;
                            (E::ToolResult, json!(call_id))
                        }
                        Decision::Final { .. } => (E::Rejected, Value::Null),
                    };
                    if self.control.stopped(s) {
                        break stopped.into();
                    }
                    let result = respond(s, model, &d);
                    if matches!(d, Decision::Final { .. }) && result.is_ok() {
                        if self.control.stopped(s) {
                            break stopped.into();
                        }
                        self.record(s, E::Final, json!(d))?;
                        s.turns.push(Turn { step, decision: d, observation: None });
                        s.status = RunStatus::Completed;
                        s.termination_reason = Some("final accepted".into());
                        return Ok(());
                    }
                    (d, kind, id, result)
                }
                Err(e @ ModelError::ContextLimit(_)) => {
                    s.status = RunStatus::BudgetExhausted;
                    break e.to_string();
                }
                Err(e @ (ModelError::Configuration(_) | ModelError::ExhaustedOutputs)) => {
                    break e.to_string()
                }
                Err(e) => {
                    let msg = match e {
                        ModelError::MalformedOutput(msg) => format!("Syntax error: {msg}"),
                        _ => e.to_string(),
                    };
                    (feedback(step), E::ModelError, Value::Null, Err(msg))
                }
            };
            let failed = result.is_err();
            let unresolved = result.as_ref().is_err_and(|e| e.contains("unresolved_effect:"));
            let observation = result.unwrap_or_else(|e| {
                s.budget.record_failure();
                if kind == E::Rejected {
                    format!("Completion rejected: {e}")
                } else {
                    e
                }
            });
            if let Some(steps) = &mut s.context_steps {
                steps.push(step);
            }
            self.record(s,kind,json!({
                "call_id":id,"observation":observation,"is_error":failed,"unresolved":unresolved,
                "max_steps":s.budget.max_steps,"plan":s.plan,"context_steps":s.context_steps,"context_summary":s.context_summary,
                "elapsed_ms":start.elapsed().as_millis()
            }))?;
            s.turns.push(Turn { step, decision, observation: Some(observation) });
            if unresolved {
                break "unresolved external effect".into();
            }
        };
        if s.status == RunStatus::Running {
            s.status = if s.remaining().is_zero() {
                RunStatus::BudgetExhausted
            } else {
                RunStatus::Failed
            };
        }
        let reason = if reason == stopped {
            if s.remaining().is_zero() {
                "execution deadline exhausted".to_owned()
            } else {
                "cancelled".to_owned()
            }
        } else {
            reason
        };
        s.termination_reason = Some(reason.clone());
        s.resources = self.control.resources.lock().expect("resource lock").clone();
        self.record(
            s,
            E::Status,
            json!({"status":s.status,"reason":reason,"resources":s.resources}),
        )
    }
}

/// Session 1 supplies a trusted, in-memory fake tool.
pub fn run(
    s: &mut Session,
    model: &mut dyn Model,
    mut tool: impl FnMut(&str, &Value) -> Result<String, String>,
) -> RunStatus {
    Driver {
        tools: &[],
        context: &ContextConfig::default(),
        store: None,
        control: &Control::default(),
        authority: json!("fixture"),
    }
    .run(s, model, |s, _, decision| match decision {
        Decision::ToolCall { name, arguments, .. } => tool(name, arguments),
        Decision::Final { .. } if s.acceptance_criteria == AcceptanceCriteria::None => {
            Ok(String::new())
        }
        _ => Err("this task requires a verifier".into()),
    })
}

pub fn run_with_verification(
    s: &mut Session,
    model: &mut dyn Model,
    registry: &ToolRegistry,
    context: &ContextConfig,
    store: &mut JsonlStore,
    computer: &dyn Computer,
    caps: &HashSet<Capability>,
) -> RunStatus {
    Control::default().workspace(s, model, registry, context, store, computer, caps)
}

/// Run an ordinary session with a pinned capability collection.
#[allow(clippy::too_many_arguments)]
pub fn run_with_limbs(
    s: &mut Session,
    model: &mut dyn Model,
    registry: &ToolRegistry,
    context: &ContextConfig,
    store: &mut JsonlStore,
    computer: &dyn Computer,
    caps: &HashSet<Capability>,
    limbs: &mut crate::limbs::LimbSession<'_>,
) -> RunStatus {
    Control::default().workspace_with_limbs(
        s,
        model,
        registry,
        context,
        store,
        computer,
        caps,
        Some(limbs),
        None,
    )
}

type LimbVerifier<'a> = dyn Fn(&Session, &crate::limbs::LimbPolicy) -> Result<(), String> + 'a;

/// An educational fixture can impose independent acceptance beyond package tests.
#[allow(clippy::too_many_arguments)]
pub(crate) fn run_with_limbs_checked(
    s: &mut Session,
    model: &mut dyn Model,
    store: &mut JsonlStore,
    computer: &dyn Computer,
    caps: &HashSet<Capability>,
    limbs: &mut crate::limbs::LimbSession<'_>,
    verify: &LimbVerifier<'_>,
) -> RunStatus {
    Control::default().workspace_with_limbs(
        s,
        model,
        &ToolRegistry::new(),
        &ContextConfig::default(),
        store,
        computer,
        caps,
        Some(limbs),
        Some(verify),
    )
}

impl Control {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn workspace(
        &self,
        s: &mut Session,
        model: &mut dyn Model,
        registry: &ToolRegistry,
        context: &ContextConfig,
        store: &mut JsonlStore,
        computer: &dyn Computer,
        caps: &HashSet<Capability>,
    ) -> RunStatus {
        self.workspace_with_limbs(s, model, registry, context, store, computer, caps, None, None)
    }

    #[allow(clippy::too_many_arguments)]
    fn workspace_with_limbs(
        &self,
        s: &mut Session,
        model: &mut dyn Model,
        registry: &ToolRegistry,
        context: &ContextConfig,
        store: &mut JsonlStore,
        computer: &dyn Computer,
        caps: &HashSet<Capability>,
        mut limbs: Option<&mut crate::limbs::LimbSession<'_>>,
        verify: Option<&LimbVerifier<'_>>,
    ) -> RunStatus {
        let anatomy = match limbs.as_ref().map(|limb| limb.check_workspace(computer)).transpose() {
            Ok(summary) => summary,
            Err(error) => {
                eprintln!("{error}");
                s.status = RunStatus::Failed;
                s.termination_reason = Some(error);
                return s.status;
            }
        };
        let mut effective_caps = caps.clone();
        if limbs.as_ref().is_some_and(|limb| !limb.policy.generated_code) {
            effective_caps.remove(&Capability::RunGeneratedCode);
            effective_caps.remove(&Capability::RunTests);
        }
        if limbs.as_ref().is_some_and(|limb| !limb.policy.morph || !limb.policy.generated_code) {
            effective_caps.remove(&Capability::Publish);
        }
        let caps = &effective_caps;
        let mut grants: Vec<_> = caps.iter().map(|c| format!("{c:?}")).collect();
        grants.sort();
        let depth = self.ancestors.len();
        let mut authority = json!({"capabilities":grants,"workspace":computer.root(),"depth":depth,"window":context.max_recent_turns,"inference_concurrency":4,"max_children":4,"max_child_depth":3});
        // The workspace cannot double as the controller's evidence store.
        if store.path().canonicalize().is_ok_and(|path| path.starts_with(computer.root())) {
            s.status = RunStatus::Failed;
            s.termination_reason = Some("journal must be outside workspace".into());
            return s.status;
        }
        let mut tools = registry.visible(caps);
        if !context.managed() {
            tools.retain(|t| t.name != "context");
        }
        if let Some(limb) = limbs.as_ref() {
            authority["limb_policy"] = json!(limb.policy);
            authority["inherited_anatomy"] = json!(anatomy);
            authority["limb_execution_host"] = json!(limb.execution_host());
            tools.extend(limb.tools(caps));
        }
        let mut children = crate::delegation::Children::new(
            store.path().with_extension("children"),
            depth,
            context,
        );
        let status =
            Driver { tools: &tools, context, store: Some(store), control: self, authority }.run(
                s,
                model,
                |session, model, d| {
                    let controlled = crate::computer::ControlledComputer {
                        inner: computer,
                        timeout: session.remaining(),
                        cancel: &self.cancel,
                    };
                    let Decision::ToolCall { name, arguments: args, .. } = d else {
                        if children.has_pending() {
                            return Err("join or cancel all children".into());
                        }
                        if !session.acceptance_gate {
                            return Ok(String::new());
                        }
                        if session.acceptance_criteria == AcceptanceCriteria::TestsMustPass
                            && !caps.contains(&Capability::RunTests)
                        {
                            return Err("test verification requires execution authority".into());
                        }
                        session.acceptance_criteria.verify(&controlled)?;
                        if let (Some(check), Some(limb)) = (verify, limbs.as_ref()) {
                            check(session, &limb.policy)?;
                        }
                        return Ok(String::new());
                    };
                    let name = name.as_str();
                    if matches!(
                        name,
                        "limb_file" | "limb_run" | "limb_checkout" | "cargo" | "publish"
                    ) {
                        return limbs.as_mut().ok_or("no limb authority")?.dispatch(
                            computer,
                            caps,
                            name,
                            args,
                            session.remaining(),
                            &self.cancel,
                        );
                    }
                    if matches!(name, "spawn" | "launch_harness" | "status" | "join" | "cancel") {
                        let result = children.dispatch(self, session, model, name, args, caps)?;
                        if name == "join" && !self.stopped(session) {
                            if let Some(path) = args.get("destination") {
                                let text =
                                    result["artifact"].as_str().ok_or("missing child artifact")?;
                                registry
                                    .dispatch(
                                        "write_file",
                                        &json!({"path":path,"content":text}),
                                        caps,
                                        &crate::computer::ControlledComputer {
                                            inner: computer,
                                            timeout: session.remaining(),
                                            cancel: &self.cancel,
                                        },
                                    )
                                    .map_err(|e| e.to_string())?;
                            }
                        }
                        Ok(match result {
                            Value::String(id) => id,
                            other => other.to_string(),
                        })
                    } else if name == "context" {
                        context.apply(session, args)
                    } else {
                        registry
                            .dispatch_with_plan(name, args, caps, &controlled, &mut session.plan)
                            .map_err(|e| e.to_string())
                    }
                },
            );
        // Join/cancel descendants before establishing the final artifact outcome.
        let child_cleanup = children.finish(s);
        drop(children);
        if s.events.last().is_some_and(|e| {
            (e.kind == EventKind::Final && s.status == RunStatus::Completed)
                || (e.kind == EventKind::Status
                    && e.payload["status"] == json!(s.status)
                    && e.payload["reason"] == json!(s.termination_reason))
        }) {
            s.resources = self.resources.lock().expect("resource lock").clone();
            let result = if s.acceptance_criteria == AcceptanceCriteria::TestsMustPass
                || s.events
                    .last()
                    .is_some_and(|e| e.payload["reason"] == "unresolved external effect")
            {
                // Workspace-generated tests are development evidence only.
                Verification::NotChecked
            } else if s.acceptance_criteria != AcceptanceCriteria::None || verify.is_some() {
                let checked = s.acceptance_criteria.verify(computer).and_then(|_| {
                    if let (Some(check), Some(limb)) = (verify, limbs.as_ref()) {
                        check(s, &limb.policy)
                    } else {
                        Ok(())
                    }
                });
                match checked {
                    Ok(()) => Verification::Passed,
                    Err(error) => Verification::Failed(error),
                }
            } else {
                Verification::NotChecked
            };
            let event = Event {
                id: s.events.len() as u64 + 1,
                timestamp_ms: now_ms(),
                kind: EventKind::Verification,
                payload: json!({"outcome":result,"resources":s.resources,"max_steps":s.budget.max_steps,"child_cleanup":child_cleanup}),
            };
            match store.append(&event) {
                Ok(()) => {
                    s.verification = result;
                    s.events.push(event);
                }
                Err(error) => {
                    eprintln!("Verification journal failed: {error}");
                    s.status = RunStatus::Failed;
                    s.termination_reason = Some(format!("verification journal failed: {error}"));
                }
            }
        }
        if s.status == RunStatus::Failed {
            s.status
        } else {
            status
        }
    }
}

/// A trusted fixture callback cannot resume a workspace or limb session.
pub fn run_with_store(
    s: &mut Session,
    model: &mut dyn Model,
    tools: &[ToolSpec],
    context: &ContextConfig,
    store: &mut JsonlStore,
    mut tool: impl FnMut(&str, &Value) -> Result<String, String>,
) -> RunStatus {
    let authority = json!({"fixture":tools,"window":context.max_recent_turns});
    Driver { tools, context, store: Some(store), control: &Control::default(), authority }.run(
        s,
        model,
        |s, _, d| match d {
            Decision::ToolCall { name, arguments, .. } => tool(name, arguments),
            Decision::Final { .. } if s.acceptance_criteria == AcceptanceCriteria::None => {
                Ok(String::new())
            }
            _ => Err("verifier required".into()),
        },
    )
}
