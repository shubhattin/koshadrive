pub use sea_orm_migration::prelude::*;

mod m20260912000000_initial_schema;
mod m20260913000000_file_chunks_search;
mod m20260914000000_file_indexing_status;
mod m20260915000000_files_debug_info;
mod m20260916000000_chats;
mod m20260930000000_chat_scope;
mod m20261116000000_chat_history_idx;
mod m20261117000000_chat_live_turn;
mod m20270101000000_usage_counters;

pub struct Migrator;

#[async_trait::async_trait]
impl MigratorTrait for Migrator {
  fn migrations() -> Vec<Box<dyn MigrationTrait>> {
    vec![
      Box::new(m20260912000000_initial_schema::Migration),
      Box::new(m20260913000000_file_chunks_search::Migration),
      Box::new(m20260914000000_file_indexing_status::Migration),
      Box::new(m20260915000000_files_debug_info::Migration),
      Box::new(m20260916000000_chats::Migration),
      Box::new(m20260930000000_chat_scope::Migration),
      Box::new(m20261116000000_chat_history_idx::Migration),
      Box::new(m20261117000000_chat_live_turn::Migration),
      Box::new(m20270101000000_usage_counters::Migration),
    ]
  }
}
