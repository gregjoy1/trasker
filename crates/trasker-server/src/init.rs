use std::{
    env, fs,
    io::{self, BufRead, IsTerminal, Write},
    path::{self, Path, PathBuf},
};

use thiserror::Error;
use trasker_domain::{
    HistoryId,
    access::{FormatError, Handle, HandleTaken, WorkspaceName},
};
use trasker_operations::{
    Identifiers, RandomIdentifiers, SystemClock,
    access::{InitializeError, Initialized, initialize},
    store::{
        StoreError,
        sqlite::{SqliteStore, StoreLock},
    },
};

use crate::{
    arguments::InitArguments,
    configuration::ServerConfiguration,
    files::{
        HomeMissing, SocketPathTooLong, WorkspaceFiles, check_socket_path,
        create_private_directory, exists, write_private_file,
    },
};

const PERMANENT: &str = "A handle is permanent. No one can change or remove it later.";

/// Makes a workspace: `docs/design/running.md`, "Make a workspace".
pub(crate) fn run(arguments: InitArguments) -> Result<(), InitError> {
    let name = WorkspaceName::new(arguments.workspace).map_err(InitError::WorkspaceName)?;
    let mut files = WorkspaceFiles::find(&name)?;

    if let Some(path) = &arguments.config {
        files.configuration = path::absolute(path).map_err(file_error(path))?;
    }

    let configuration =
        ServerConfiguration::new(&files.data, &files.socket, &files.snapshots).to_toml()?;

    check_socket_path(&files.socket).map_err(InitError::SocketPathTooLong)?;
    refuse_if_exists(&files.directory)?;
    refuse_if_exists(&files.configuration)?;

    let handle = select_handle(arguments.handle, arguments.yes)?;

    create_workspace_directory(&files.directory)?;
    fill(&files, &configuration, name.clone(), handle.clone()).map_err(|source| {
        InitError::Incomplete {
            directory: files.directory.clone(),
            source: Box::new(source),
        }
    })?;

    write!(
        io::stdout(),
        "Made the workspace {name}.\n  \
         Human: {handle}, a workspace admin\n  \
         Agent: {agent}, without grants\n  \
         Tokens: {tokens}\n  \
         Configuration: {configuration}\n\
         Start its server: trasker-server start {name}{flag}\n",
        agent = Handle::first_agent(),
        tokens = files.tokens.display(),
        configuration = files.configuration.display(),
        flag = if arguments.config.is_some() {
            format!(" --config {}", files.configuration.display())
        } else {
            String::new()
        },
    )
    .map_err(InitError::Terminal)
}

fn refuse_if_exists(path: &Path) -> Result<(), InitError> {
    if exists(path).map_err(file_error(path))? {
        return Err(InitError::Exists(path.to_owned()));
    }

    Ok(())
}

/// Makes the directory in one step. Thus only one of two parallel commands
/// continues.
fn create_workspace_directory(directory: &Path) -> Result<(), InitError> {
    if let Some(parent) = directory.parent() {
        fs::create_dir_all(parent).map_err(file_error(parent))?;
    }

    create_private_directory(directory).map_err(|error| {
        if error.kind() == io::ErrorKind::AlreadyExists {
            InitError::Exists(directory.to_owned())
        } else {
            file_error(directory)(error)
        }
    })
}

/// Writes the server configuration last. Without it no server starts, so no
/// one uses a workspace that is not complete.
fn fill(
    files: &WorkspaceFiles,
    configuration: &str,
    name: WorkspaceName,
    handle: Handle,
) -> Result<(), InitError> {
    for directory in [&files.data, &files.snapshots, &files.tokens, &files.run] {
        create_private_directory(directory).map_err(file_error(directory))?;
    }

    let ids = RandomIdentifiers;
    let lock = StoreLock::acquire(&files.store)?;
    let store = SqliteStore::create(lock, HistoryId::new(ids.next()))?;
    let Initialized { human, agent } = initialize(&store, &SystemClock, &ids, name, handle)?;

    for (token, secret) in [("human", human), ("agent", agent)] {
        let path = files.tokens.join(token);

        write_private_file(&path, secret.expose()).map_err(file_error(&path))?;
    }

    if let Some(parent) = files.configuration.parent() {
        fs::create_dir_all(parent).map_err(file_error(parent))?;
    }

    write_private_file(&files.configuration, configuration)
        .map_err(file_error(&files.configuration))
}

/// Finds the handle of the human, and makes sure that the user knows that it
/// is permanent.
fn select_handle(given: Option<String>, yes: bool) -> Result<Handle, InitError> {
    let mut terminal = io::stderr();
    let suggested = suggest_handle();
    let given = given.map(check_handle).transpose()?;

    writeln!(terminal, "{PERMANENT}").map_err(InitError::Terminal)?;

    if yes {
        return given.or(suggested).ok_or(InitError::NoSuggestion);
    }

    if !io::stdin().is_terminal() {
        return Err(InitError::ConfirmationRequired);
    }

    let mut input = io::stdin().lock();

    match given {
        Some(handle) => {
            let answer = ask(&mut input, &format!("Use the handle {handle}? [y/N] "))?;

            if ["y", "yes"].contains(&answer.to_lowercase().as_str()) {
                Ok(handle)
            } else {
                Err(InitError::Declined)
            }
        }
        None => ask_handle(&mut input, suggested.as_ref()),
    }
}

fn suggest_handle() -> Option<Handle> {
    let user = env::var("USER").or_else(|_| env::var("LOGNAME")).ok()?;

    Handle::suggest(&user).filter(|handle| handle.check_for_first_human().is_ok())
}

fn check_handle(text: String) -> Result<Handle, InitError> {
    let handle = Handle::new(text).map_err(InitError::Handle)?;

    handle.check_for_first_human()?;

    Ok(handle)
}

fn ask_handle(input: &mut dyn BufRead, suggested: Option<&Handle>) -> Result<Handle, InitError> {
    let question = match suggested {
        Some(handle) => format!("Your handle [{handle}]: "),
        None => "Your handle: ".to_owned(),
    };

    loop {
        let answer = ask(input, &question)?;

        if answer.is_empty()
            && let Some(handle) = suggested
        {
            return Ok(handle.clone());
        }

        match check_handle(answer) {
            Ok(handle) => return Ok(handle),
            Err(error) => writeln!(io::stderr(), "{error}").map_err(InitError::Terminal)?,
        }
    }
}

fn ask(input: &mut dyn BufRead, question: &str) -> Result<String, InitError> {
    let mut terminal = io::stderr();
    let mut answer = String::new();

    write!(terminal, "{question}").map_err(InitError::Terminal)?;
    terminal.flush().map_err(InitError::Terminal)?;

    if input.read_line(&mut answer).map_err(InitError::Terminal)? == 0 {
        return Err(InitError::Declined);
    }

    Ok(answer.trim().to_owned())
}

fn file_error(path: &Path) -> impl FnOnce(io::Error) -> InitError {
    let path = path.to_owned();

    move |source| InitError::File { path, source }
}

/// The reason that `init` made no workspace.
#[derive(Debug, Error)]
pub(crate) enum InitError {
    #[error("the workspace name {0}")]
    WorkspaceName(FormatError),
    #[error("the handle {0}")]
    Handle(FormatError),
    #[error(transparent)]
    HandleTaken(#[from] HandleTaken),
    #[error(transparent)]
    HomeMissing(#[from] HomeMissing),
    #[error("a path in the server configuration is not correct UTF-8")]
    Path(#[from] toml::ser::Error),
    #[error("{0}. Use a shorter workspace name, or set XDG_DATA_HOME to a shorter path")]
    SocketPathTooLong(SocketPathTooLong),
    #[error(
        "{} exists already, and init does not change or delete it. \
         If an earlier init stopped too soon, delete it yourself",
        .0.display()
    )]
    Exists(PathBuf),
    #[error("without a terminal, init needs --yes")]
    ConfirmationRequired,
    #[error("the user name on the computer gives no handle, so use --handle")]
    NoSuggestion,
    #[error("stopped, and made nothing")]
    Declined,
    #[error("cannot use the terminal")]
    Terminal(#[source] io::Error),
    #[error("cannot use {}", path.display())]
    File { path: PathBuf, source: io::Error },
    #[error("the workspace is not complete. Delete {} before you try again", directory.display())]
    Incomplete {
        directory: PathBuf,
        source: Box<Self>,
    },
    #[error(transparent)]
    Store(#[from] StoreError),
    #[error(transparent)]
    Initialize(#[from] InitializeError),
}

impl InitError {
    /// Says if the user must correct the command itself.
    pub(crate) fn is_wrong_command(&self) -> bool {
        matches!(self, Self::WorkspaceName(_) | Self::Handle(_))
    }
}
