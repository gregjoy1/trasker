use trasker_domain::collaboration::FileLimit;
use trasker_operations::{
    collaboration::{
        ReceivedFile, add_artifact, add_comment, ask_question, reply_to_question, withdraw_question,
    },
    planning::{create_project, set_project_status},
};
use trasker_protocol::{
    AddArtifact, AddComment, ArtifactUsage, AskQuestion, CreateProject, NewArtifact, ProjectStatus,
    ReplyToQuestion, SetProjectStatus, WithdrawQuestion,
};
use uuid::Uuid;

use super::{
    SampleError,
    workspace::{
        SampleActor::{self, Human},
        SampleWorkspace, checked,
    },
};

/// The contents of a new file.
#[derive(Clone, Copy)]
pub(crate) struct SampleFile {
    pub(crate) name: &'static str,
    pub(crate) media_type: &'static str,
    pub(crate) contents: &'static str,
}

impl SampleWorkspace {
    /// Makes a project that is in progress.
    pub(crate) fn project(&self, project: &CreateProject) -> Result<(), SampleError> {
        let human = self.sender(Human)?;
        let created = create_project(self.context(), &human, checked(project)?).result?;
        let active = checked(&SetProjectStatus {
            project: created.id.to_string(),
            status: ProjectStatus::Active,
        })?;

        set_project_status(self.context(), &human, active).result?;

        Ok(())
    }

    pub(crate) fn comment(
        &self,
        actor: SampleActor,
        comment: &AddComment,
    ) -> Result<(), SampleError> {
        add_comment(self.context(), &self.sender(actor)?, checked(comment)?).result?;

        Ok(())
    }

    /// Gives the identifier of the new question.
    pub(crate) fn ask(
        &self,
        actor: SampleActor,
        task: &str,
        asked_actor: &str,
        body: &str,
    ) -> Result<Uuid, SampleError> {
        let request = checked(&AskQuestion {
            task: task.to_owned(),
            asked_actor: asked_actor.to_owned(),
            body: body.to_owned(),
            origin: None,
            artifacts: Vec::new(),
        })?;
        let question = ask_question(self.context(), &self.sender(actor)?, request).result?;

        Ok(question.row.id)
    }

    /// `accept` makes the reply the answer.
    pub(crate) fn reply(
        &self,
        actor: SampleActor,
        question: Uuid,
        body: &str,
        accept: bool,
    ) -> Result<(), SampleError> {
        let request = checked(&ReplyToQuestion {
            question: question.to_string(),
            body: body.to_owned(),
            origin: None,
            accept,
            replace: false,
        })?;

        reply_to_question(self.context(), &self.sender(actor)?, request).result?;

        Ok(())
    }

    pub(crate) fn withdraw(&self, actor: SampleActor, question: Uuid) -> Result<(), SampleError> {
        let request = checked(&WithdrawQuestion {
            question: question.to_string(),
        })?;

        withdraw_question(self.context(), &self.sender(actor)?, request).result?;

        Ok(())
    }

    pub(crate) fn add_artifact(
        &self,
        actor: SampleActor,
        task: &str,
        artifact: NewArtifact,
    ) -> Result<(), SampleError> {
        let request = checked(&AddArtifact {
            task: Some(task.to_owned()),
            comment: None,
            project: None,
            artifact,
            replaces: None,
        })?;

        add_artifact(self.context(), &self.sender(actor)?, request).result?;

        Ok(())
    }

    /// Sends a file, and adds it to a task.
    pub(crate) fn file(
        &self,
        actor: SampleActor,
        task: &str,
        artifact: NewArtifact,
        file: SampleFile,
    ) -> Result<(), SampleError> {
        let size = file.contents.len() as u64;
        let mut received = ReceivedFile::start(
            self.context(),
            &self.sender(actor)?,
            FileLimit::new(size),
            Some(size),
        )?;

        received.write(file.contents.as_bytes())?;

        let upload = received.finish()?;

        self.add_artifact(
            actor,
            task,
            NewArtifact {
                upload: Some(upload.id.to_string()),
                content_hash: Some(upload.content_hash),
                file_name: Some(file.name.to_owned()),
                media_type: Some(file.media_type.to_owned()),
                ..artifact
            },
        )
    }
}

/// An artifact without its link or its file.
pub(crate) fn artifact(usage: ArtifactUsage, title: &str) -> NewArtifact {
    NewArtifact {
        title: title.to_owned(),
        uri: None,
        upload: None,
        content_hash: None,
        file_name: None,
        media_type: None,
        usage,
        kind: None,
        origin: None,
    }
}

/// An internal comment.
pub(crate) fn comment(task: &str, body: &str) -> AddComment {
    AddComment {
        task: task.to_owned(),
        body: body.to_owned(),
        origin: None,
    }
}
