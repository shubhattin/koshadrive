//! Initial schema, mirroring `schema/schema.ts` via drizzle SQL.
//!
//! Tables:
//! - `folders`: id (**nanoid** text PK, app-generated), name,
//!   createdAt/updatedAt (timestamptz), userId (nullable text),
//!   parentId (nullable self-FK, cascade delete).
//! - `files`: id (**nanoid** text PK, app-generated), name, s3Key (unique),
//!   mimeType, size (bigint), createdAt/updatedAt (timestamptz), userId (text),
//!   folderId (nullable FK, cascade delete).
//!
//! Column names keep the drizzle camelCase spelling (`s3Key`, `createdAt`, …)
//! so SeaORM stays compatible with drizzle-generated migrations.

use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

#[derive(DeriveIden)]
enum Folders {
  Table,
  Id,
  Name,
  #[sea_orm(iden = "createdAt")]
  CreatedAt,
  #[sea_orm(iden = "updatedAt")]
  UpdatedAt,
  #[sea_orm(iden = "userId")]
  UserId,
  #[sea_orm(iden = "parentId")]
  ParentId,
}

#[derive(DeriveIden)]
enum Files {
  Table,
  Id,
  Name,
  #[sea_orm(iden = "s3Key")]
  S3Key,
  #[sea_orm(iden = "mimeType")]
  MimeType,
  Size,
  #[sea_orm(iden = "createdAt")]
  CreatedAt,
  #[sea_orm(iden = "updatedAt")]
  UpdatedAt,
  #[sea_orm(iden = "userId")]
  UserId,
  #[sea_orm(iden = "folderId")]
  FolderId,
}

#[async_trait::async_trait]
impl MigrationTrait for Migration {
  async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
    // `folders` first: `files.folderId` references it.
    manager
      .create_table(
        Table::create()
          .table(Folders::Table)
          .if_not_exists()
          .col(
            // nanoid — generated in application code (no DB default).
            ColumnDef::new(Folders::Id).text().not_null().primary_key(),
          )
          .col(ColumnDef::new(Folders::Name).string_len(255).not_null())
          .col(
            ColumnDef::new(Folders::CreatedAt)
              .timestamp_with_time_zone()
              .not_null()
              .default(Expr::current_timestamp()),
          )
          .col(
            ColumnDef::new(Folders::UpdatedAt)
              .timestamp_with_time_zone()
              .not_null()
              .default(Expr::current_timestamp()),
          )
          .col(ColumnDef::new(Folders::UserId).text().null())
          .col(ColumnDef::new(Folders::ParentId).text().null())
          .foreign_key(
            ForeignKey::create()
              .name("folders_parentId_folders_id_fk")
              .from(Folders::Table, Folders::ParentId)
              .to(Folders::Table, Folders::Id)
              .on_delete(ForeignKeyAction::Cascade)
              .on_update(ForeignKeyAction::NoAction),
          )
          .to_owned(),
      )
      .await?;

    manager
      .create_table(
        Table::create()
          .table(Files::Table)
          .if_not_exists()
          .col(
            // nanoid — generated in application code (no DB default).
            ColumnDef::new(Files::Id).text().not_null().primary_key(),
          )
          .col(ColumnDef::new(Files::Name).string_len(255).not_null())
          .col(ColumnDef::new(Files::S3Key).string_len(1024).not_null())
          .col(ColumnDef::new(Files::MimeType).string_len(100).not_null())
          .col(ColumnDef::new(Files::Size).big_integer().not_null())
          .col(
            ColumnDef::new(Files::CreatedAt)
              .timestamp_with_time_zone()
              .not_null()
              .default(Expr::current_timestamp()),
          )
          .col(
            ColumnDef::new(Files::UpdatedAt)
              .timestamp_with_time_zone()
              .not_null()
              .default(Expr::current_timestamp()),
          )
          .col(ColumnDef::new(Files::UserId).text().not_null())
          .col(ColumnDef::new(Files::FolderId).text().null())
          .foreign_key(
            ForeignKey::create()
              .name("files_folderId_folders_id_fk")
              .from(Files::Table, Files::FolderId)
              .to(Folders::Table, Folders::Id)
              .on_delete(ForeignKeyAction::Cascade)
              .on_update(ForeignKeyAction::NoAction),
          )
          .to_owned(),
      )
      .await?;

    // Unique key on `files.s3Key` (same name as the drizzle SQL).
    manager
      .create_index(
        Index::create()
          .if_not_exists()
          .name("files_s3Key_unique")
          .table(Files::Table)
          .col(Files::S3Key)
          .unique()
          .to_owned(),
      )
      .await?;
    // Lookup helpers (not in the drizzle SQL; plain non-unique indexes).
    manager
      .create_index(
        Index::create()
          .if_not_exists()
          .name("idx_folders_user_id")
          .table(Folders::Table)
          .col(Folders::UserId)
          .to_owned(),
      )
      .await?;
    manager
      .create_index(
        Index::create()
          .if_not_exists()
          .name("idx_folders_parent_id")
          .table(Folders::Table)
          .col(Folders::ParentId)
          .to_owned(),
      )
      .await?;
    manager
      .create_index(
        Index::create()
          .if_not_exists()
          .name("idx_files_user_id")
          .table(Files::Table)
          .col(Files::UserId)
          .to_owned(),
      )
      .await?;
    manager
      .create_index(
        Index::create()
          .if_not_exists()
          .name("idx_files_folder_id")
          .table(Files::Table)
          .col(Files::FolderId)
          .to_owned(),
      )
      .await?;

    Ok(())
  }

  async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
    for name in [
      "idx_files_folder_id",
      "idx_files_user_id",
      "idx_folders_parent_id",
      "idx_folders_user_id",
      "files_s3Key_unique",
    ] {
      manager
        .drop_index(Index::drop().name(name).to_owned())
        .await?;
    }
    manager
      .drop_table(Table::drop().table(Files::Table).to_owned())
      .await?;
    manager
      .drop_table(Table::drop().table(Folders::Table).to_owned())
      .await?;
    Ok(())
  }
}
