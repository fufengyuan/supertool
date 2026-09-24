/// SuperTool Core Library
/// Shared business logic, database operations, and models used by both
/// the Tauri GUI and the CLI (stool).
pub mod commands_account;
pub mod commands_alert;
pub mod commands_cicd;
pub mod commands_data_backup;
pub mod commands_database;
pub mod commands_es;
pub mod commands_fetch;
pub mod commands_git_sync;
pub mod commands_im;
pub mod commands_lan;
pub mod commands_logs;
pub mod db;
pub mod db_ops;
pub mod db_pool;
pub mod encryption;
pub mod es;
pub mod lan;
pub mod lan_emitter;
pub mod logic;

// Re-export the main entry point
pub use db::Database;
pub use logic::CoreService;
