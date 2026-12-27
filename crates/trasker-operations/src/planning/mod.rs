//! The commands and queries for projects.

mod project;

pub use project::{
    ArchiveProject, CreateProject, ListProjects, RestoreProject, SetProjectStatus, ShowProject,
    UpdateProject, archive_project, create_project, list_projects, restore_project,
    set_project_status, show_project, update_project,
};
