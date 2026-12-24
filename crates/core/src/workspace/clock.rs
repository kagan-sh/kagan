use super::Workspace;

impl Workspace {
    pub fn clock_now(&self) -> kg_domain::Timestamp {
        let elapsed = self.runtime.now().duration_since(self.clock.1);
        let millis = i64::try_from(elapsed.as_millis()).unwrap_or(i64::MAX);
        kg_domain::Timestamp(self.clock.0.0.saturating_add(millis))
    }
}
