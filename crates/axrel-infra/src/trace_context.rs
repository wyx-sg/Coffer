//! Task-local trace/task context shared by daemon middleware, audit writes and logs.

use std::future::Future;

tokio::task_local! {
    static CURRENT_TRACE: String;
    static CURRENT_TASK: String;
}

pub async fn scope_trace<F: Future>(trace_id: String, future: F) -> F::Output {
    CURRENT_TRACE.scope(trace_id, future).await
}

pub async fn scope_trace_task<F: Future>(
    trace_id: String,
    task_id: Option<String>,
    future: F,
) -> F::Output {
    CURRENT_TRACE
        .scope(trace_id, async move {
            match task_id {
                Some(task) => CURRENT_TASK.scope(task, future).await,
                None => future.await,
            }
        })
        .await
}

#[must_use]
pub fn current_trace() -> String {
    CURRENT_TRACE.try_with(Clone::clone).unwrap_or_default()
}

#[must_use]
pub fn current_task() -> Option<String> {
    CURRENT_TASK.try_with(Clone::clone).ok()
}
