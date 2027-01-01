//! Owner-scoped document filter shared by search and chat tools.
//!
//! An empty file list and a missing folder mean "no extra limit". A non-empty
//! file list keeps only those file ids. A folder id keeps files in that folder
//! and its descendants (max depth 25). Both limits can apply together.
//! Callers still filter `files."userId"` themselves; the folder walk does too.

/// Document scope applied in SQL. `None` fields add no restriction.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DocScope {
  pub file_ids: Option<Vec<String>>,
  pub folder_id: Option<String>,
}

impl DocScope {
  pub fn all() -> Self {
    Self::default()
  }

  pub fn files(ids: Vec<String>) -> Self {
    let mut file_ids = Vec::new();
    for id in ids {
      let id = id.trim().to_string();
      if id.is_empty() || file_ids.contains(&id) {
        continue;
      }
      file_ids.push(id);
    }
    Self {
      file_ids: if file_ids.is_empty() {
        None
      } else {
        Some(file_ids)
      },
      folder_id: None,
    }
  }

  pub fn folder(id: impl Into<String>) -> Self {
    let id = id.into().trim().to_string();
    Self {
      file_ids: None,
      folder_id: if id.is_empty() { None } else { Some(id) },
    }
  }

  pub fn is_all(&self) -> bool {
    self.file_ids.is_none() && self.folder_id.is_none()
  }

  /// JSON array for `jsonb_array_elements_text`, or SQL NULL when unrestricted.
  pub fn file_ids_value(&self) -> sea_orm::Value {
    match &self.file_ids {
      Some(ids) if !ids.is_empty() => {
        let value =
          serde_json::Value::Array(ids.iter().cloned().map(serde_json::Value::String).collect());
        sea_orm::Value::Json(Some(Box::new(value)))
      }
      _ => sea_orm::Value::Json(None),
    }
  }

  pub fn folder_value(&self) -> sea_orm::Value {
    match &self.folder_id {
      Some(id) => sea_orm::Value::String(Some(id.clone())),
      None => sea_orm::Value::String(None),
    }
  }
}

/// `AND` clauses for a query that already aliases files as `f`.
///
/// `file_ph`, `folder_ph`, and `user_ph` are bound placeholders (`$5`, `$4`).
pub fn and_scope(file_ph: &str, folder_ph: &str, user_ph: &str) -> String {
  format!(
    r#"AND (
  {file_ph}::jsonb IS NULL
  OR f."id" IN (SELECT jsonb_array_elements_text({file_ph}::jsonb))
)
AND (
  {folder_ph}::text IS NULL
  OR f."folderId" IN (
    WITH RECURSIVE folder_tree AS (
      SELECT "id", 1 AS depth FROM "folders"
      WHERE "id" = {folder_ph} AND "userId" = {user_ph}
      UNION ALL
      SELECT child."id", parent.depth + 1
      FROM "folders" child
      INNER JOIN folder_tree parent ON child."parentId" = parent."id"
      WHERE child."userId" = {user_ph} AND parent.depth < 25
    )
    SELECT "id" FROM folder_tree
  )
)
"#
  )
}

#[cfg(test)]
mod tests {
  use super::DocScope;

  #[test]
  fn empty_file_list_does_not_match_nothing() {
    assert!(DocScope::files(vec![]).is_all());
    assert!(DocScope::files(vec!["  ".into()]).is_all());
  }

  #[test]
  fn folder_and_files_are_independent() {
    let files = DocScope::files(vec!["a".into(), " a ".into()]);
    assert_eq!(files.file_ids.as_deref().map(|ids| ids.len()), Some(1));
    assert!(files.folder_id.is_none());
    let folder = DocScope::folder("  fld  ");
    assert_eq!(folder.folder_id.as_deref(), Some("fld"));
    assert!(folder.file_ids.is_none());
  }

  #[test]
  fn scope_sql_keeps_the_owner_check() {
    let sql = super::and_scope("$8", "$9", "$4");
    assert!(sql.contains(r#""userId" = $4"#));
    assert!(sql.contains("$8::jsonb"));
    assert!(sql.contains("$9"));
    assert!(sql.contains("parent.depth < 25"));
  }
}
