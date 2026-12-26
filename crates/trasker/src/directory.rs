use std::{
    env, fs, io,
    path::{Path, PathBuf},
};

/// The place of a directory, with all symbolic links resolved.
#[derive(Debug)]
pub(crate) struct Location {
    directory: PathBuf,
    checkout: Option<Checkout>,
}

/// The files of a git repository that contain a directory.
#[derive(Debug)]
struct Checkout {
    root: PathBuf,
    /// The root of the main checkout, if this is a linked worktree.
    main: Option<PathBuf>,
}

impl Location {
    pub(crate) fn current() -> io::Result<Self> {
        Self::of(&env::current_dir()?)
    }

    fn of(directory: &Path) -> io::Result<Self> {
        let directory = directory.canonicalize()?;
        let checkout = directory.ancestors().find_map(Checkout::at);

        Ok(Self {
            directory,
            checkout,
        })
    }

    /// The directory that `trasker init` connects. In a repository, it is the
    /// root of the main checkout.
    pub(crate) fn to_connect(&self) -> &Path {
        match &self.checkout {
            Some(checkout) => checkout.main.as_ref().unwrap_or(&checkout.root),
            None => &self.directory,
        }
    }

    /// The paths to look for in the configuration, in this order. In a linked
    /// worktree, the same place in the main checkout comes first.
    pub(crate) fn paths(&self) -> Vec<PathBuf> {
        let in_main = self.checkout.as_ref().and_then(|checkout| {
            let below = self.directory.strip_prefix(&checkout.root).ok()?;

            Some(checkout.main.as_ref()?.join(below))
        });

        in_main
            .into_iter()
            .chain([self.directory.clone()])
            .collect()
    }
}

impl Checkout {
    /// Gives nothing if this directory is not the root of a checkout.
    fn at(root: &Path) -> Option<Self> {
        let git = root.join(".git");
        let main = if git.is_dir() {
            None
        } else {
            main_checkout(root, &fs::read_to_string(git).ok()?)
        };

        Some(Self {
            root: root.to_owned(),
            main,
        })
    }
}

/// Reads the file `.git`, which a linked worktree and a submodule have in place
/// of a directory. The format is in `man gitrepository-layout`.
///
/// It gives nothing for a submodule, which has no `commondir`, and for a
/// worktree of a bare repository, which has no main checkout.
fn main_checkout(root: &Path, git_file: &str) -> Option<PathBuf> {
    let git_directory = root.join(git_file.strip_prefix("gitdir:")?.trim());
    let common = fs::read_to_string(git_directory.join("commondir")).ok()?;
    let common = git_directory.join(common.trim()).canonicalize().ok()?;

    if common.file_name()? != ".git" {
        return None;
    }

    common.parent().map(Path::to_owned)
}

#[cfg(test)]
mod tests {
    use tempfile::TempDir;

    use super::*;

    /// Makes the files that git makes for a repository with a linked worktree.
    fn repository_with_worktree(home: &Path) -> (PathBuf, PathBuf) {
        let [main, worktree] = ["Sites/shop", "worktrees/fix"].map(|path| home.join(path));
        let git_directory = main.join(".git/worktrees/fix");

        fs::create_dir_all(&git_directory).unwrap();
        fs::create_dir_all(worktree.join("src")).unwrap();
        fs::write(git_directory.join("commondir"), "../..\n").unwrap();
        fs::write(
            worktree.join(".git"),
            format!("gitdir: {}\n", git_directory.display()),
        )
        .unwrap();

        (main, worktree)
    }

    fn home() -> (TempDir, PathBuf) {
        let home = TempDir::new().unwrap();
        // The temporary directory of macOS is behind a symbolic link.
        let path = home.path().canonicalize().unwrap();

        (home, path)
    }

    #[test]
    fn a_linked_worktree_looks_in_the_main_checkout_first() {
        let (_home, home) = home();
        let (main, worktree) = repository_with_worktree(&home);
        let location = Location::of(&worktree.join("src")).unwrap();

        assert_eq!(location.to_connect(), main);
        assert_eq!(location.paths(), [main.join("src"), worktree.join("src")]);
    }

    #[test]
    fn a_checkout_connects_its_root_and_another_directory_itself() {
        let (_home, home) = home();
        let (main, _) = repository_with_worktree(&home);
        let below = main.join("src/deep");

        fs::create_dir_all(&below).unwrap();

        let in_checkout = Location::of(&below).unwrap();
        let outside = Location::of(&home).unwrap();

        assert_eq!(in_checkout.to_connect(), main);
        assert_eq!(in_checkout.paths(), [below]);
        assert_eq!(outside.to_connect(), home);
        assert_eq!(outside.paths(), [home]);
    }

    #[test]
    fn a_submodule_and_a_worktree_of_a_bare_repository_stand_alone() {
        let (_home, home) = home();
        let submodule = home.join("shop/library");
        let worktree = home.join("bare/fix");
        let git_directory = home.join("bare/shop.git/worktrees/fix");

        for directory in [
            &submodule,
            &worktree,
            &git_directory,
            &home.join("shop/.git/modules/library"),
        ] {
            fs::create_dir_all(directory).unwrap();
        }

        fs::write(submodule.join(".git"), "gitdir: ../.git/modules/library\n").unwrap();
        fs::write(worktree.join(".git"), "gitdir: ../shop.git/worktrees/fix\n").unwrap();
        fs::write(git_directory.join("commondir"), "../..\n").unwrap();

        for root in [submodule, worktree] {
            let location = Location::of(&root).unwrap();

            assert_eq!(location.to_connect(), root);
            assert_eq!(location.paths(), [root]);
        }
    }
}
