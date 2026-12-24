use std::{
    cell::RefCell,
    rc::Rc,
    time::{Duration, Instant},
};

use rquickjs::{Ctx, Error as JsError, JobError, Runtime, Value as JsValue};

use crate::{ScriptError, clock::thread_cpu_time};

pub(crate) struct Budget {
    cpu_deadline: Option<Duration>,
    wall_deadline: Option<Instant>,
    interrupted: bool,
}

pub(crate) type SharedBudget = Rc<RefCell<Budget>>;

pub(crate) fn shared() -> SharedBudget {
    Rc::new(RefCell::new(Budget {
        cpu_deadline: None,
        wall_deadline: None,
        interrupted: false,
    }))
}

pub(crate) fn install(runtime: &Runtime, budget: SharedBudget) {
    runtime.set_interrupt_handler(Some(Box::new(move || {
        let mut state = budget.borrow_mut();
        let expired = state
            .wall_deadline
            .is_some_and(|deadline| Instant::now() >= deadline)
            || state
                .cpu_deadline
                .zip(thread_cpu_time())
                .is_some_and(|(deadline, now)| now >= deadline);
        if expired {
            state.interrupted = true;
        }
        expired
    })));
}

pub(crate) fn arm(budget: &SharedBudget, limit: Duration, wall: Duration) {
    let mut state = budget.borrow_mut();
    let started = thread_cpu_time();
    state.cpu_deadline = started.map(|started| started + limit);
    state.wall_deadline = Some(
        Instant::now()
            + if started.is_some() {
                wall.max(limit)
            } else {
                limit
            },
    );
    state.interrupted = false;
}

pub(crate) fn disarm(budget: &SharedBudget) -> bool {
    let mut state = budget.borrow_mut();
    state.cpu_deadline = None;
    state.wall_deadline = None;
    std::mem::replace(&mut state.interrupted, false)
}

pub(crate) fn interrupted(budget: &SharedBudget) -> bool {
    budget.borrow().interrupted
}

pub(crate) fn classify(
    ctx: &Ctx<'_>,
    error: &JsError,
    interrupted: bool,
    module_error: Option<String>,
) -> ScriptError {
    let is_exception = matches!(error, JsError::Exception);
    if interrupted {
        if is_exception {
            let _ = ctx.catch();
        }
        return ScriptError::Budget;
    }
    if let Some(specifier) = module_error {
        if is_exception {
            let _ = ctx.catch();
        }
        return ScriptError::Module { specifier };
    }
    if matches!(error, JsError::Allocation) {
        return ScriptError::Memory;
    }
    if is_exception {
        let thrown = ctx.catch();
        let (message, stack) = describe_thrown(ctx, &thrown);
        if is_out_of_memory(&message) || (message == "null" && heap_nearly_full(ctx)) {
            return ScriptError::Memory;
        }
        if is_stack_overflow(&message, stack.as_deref()) {
            return ScriptError::Stack;
        }
        ScriptError::Thrown { message, stack }
    } else {
        ScriptError::Thrown {
            message: error.to_string(),
            stack: None,
        }
    }
}

pub(crate) fn classify_job(
    ctx: &Ctx<'_>,
    error: &JobError,
    interrupted: bool,
    module_error: Option<String>,
) -> ScriptError {
    if interrupted {
        return ScriptError::Budget;
    }
    if let Some(specifier) = module_error {
        return ScriptError::Module { specifier };
    }
    let thrown = match error.clone().into_value(ctx) {
        Ok(thrown) => thrown,
        Err(error) => {
            return ScriptError::Thrown {
                message: error.to_string(),
                stack: None,
            };
        }
    };
    let (message, stack) = describe_thrown(ctx, &thrown);
    if is_out_of_memory(&message) || (message == "null" && heap_nearly_full(ctx)) {
        ScriptError::Memory
    } else if is_stack_overflow(&message, stack.as_deref()) {
        ScriptError::Stack
    } else {
        ScriptError::Thrown { message, stack }
    }
}

fn describe_exception(exception: &rquickjs::Exception<'_>) -> (String, Option<String>) {
    let raw = exception.message().unwrap_or_default();
    let message = if raw.is_empty() {
        match exception.get::<_, Option<String>>("name").ok().flatten() {
            Some(name) if !name.is_empty() => name,
            _ => "Error".to_owned(),
        }
    } else {
        match exception.get::<_, Option<String>>("name").ok().flatten() {
            Some(name) if !name.is_empty() && name != "Error" => format!("{name}: {raw}"),
            _ => raw,
        }
    };
    let stack = exception.stack().filter(|stack| !stack.trim().is_empty());
    (message, stack)
}

fn describe_thrown<'js>(ctx: &Ctx<'js>, value: &JsValue<'js>) -> (String, Option<String>) {
    if let Some(exception) = value.as_exception() {
        return describe_exception(exception);
    }
    if let Some(text) = value.as_string().and_then(|text| text.to_string().ok()) {
        return (text, None);
    }
    if value.is_null() {
        return ("null".into(), None);
    }
    if value.is_undefined() {
        return ("undefined".into(), None);
    }
    let text = ctx
        .json_stringify(value.clone())
        .ok()
        .flatten()
        .and_then(|text| text.to_string().ok())
        .unwrap_or_else(|| value.type_name().to_owned());
    (text, None)
}

fn is_out_of_memory(message: &str) -> bool {
    message.to_ascii_lowercase().contains("out of memory")
}

fn is_stack_overflow(message: &str, stack: Option<&str>) -> bool {
    let haystack = format!("{message}\n{}", stack.unwrap_or_default()).to_ascii_lowercase();
    haystack.contains("maximum call stack size exceeded")
        || haystack.contains("stack overflow")
        || haystack.contains("out of stack space")
}

fn heap_nearly_full(ctx: &Ctx<'_>) -> bool {
    let mut usage = std::mem::MaybeUninit::<rquickjs::qjs::JSMemoryUsage>::zeroed();
    // SAFETY: `ctx` is live for this call, and JS_ComputeMemoryUsage only writes into the struct.
    let usage = unsafe {
        let runtime = rquickjs::qjs::JS_GetRuntime(ctx.as_raw().as_ptr());
        rquickjs::qjs::JS_ComputeMemoryUsage(runtime, usage.as_mut_ptr());
        usage.assume_init()
    };
    let used = u64::try_from(usage.malloc_size).unwrap_or(0);
    let limit = u64::try_from(usage.malloc_limit)
        .ok()
        .filter(|limit| *limit > 0 && *limit < u64::MAX >> 1);
    limit.is_some_and(|limit| used >= limit - limit / 10)
}
