use crate::{Result, Store};

impl Store {
    pub fn test_execute_batch(&self, sql: &str) -> Result<()> {
        self.conn.execute_batch(sql)?;
        Ok(())
    }
}
