//! Application-generated public IDs (**nanoid**).
//!
//! Folder / file primary keys are `text` in Postgres (not UUID). Call [`new_id`]
//! when inserting rows — there is no DB-side default.

use nanoid::nanoid;

/// Default nanoid length (URL-safe alphabet).
pub const ID_LENGTH: usize = 21;

/// Generate a new nanoid string for `files.id` / `folders.id`.
pub fn new_id() -> String {
  nanoid!(ID_LENGTH)
}
