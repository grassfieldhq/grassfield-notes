//! Whole syncs between "computers" (data folders) through a local git repository.

use super::ENV_LOCK;
use crate::model::*;
use crate::sync::{apply, run, Input, Mass, Outcome};
use std::path::{Path, PathBuf};
use std::process::Command;

struct World {
    base: PathBuf,
    _turn: std::sync::MutexGuard<'static, ()>,
}

struct Computer {
    data: PathBuf,
    lib: Library,
}

impl World {
    fn new(name: &str) -> World {
        let turn = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let base = std::env::temp_dir().join(format!("gf-sync-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        let w = World { base, _turn: turn };
        w.repository("remote");
        w
    }

    fn repository(&self, name: &str) -> PathBuf {
        let p = self.base.join(name);
        assert!(Command::new("git").args(["init", "-q", "--bare"]).arg(&p).status().unwrap().success());
        p
    }

    fn computer(&self, name: &str, lib: Library) -> Computer {
        let mut lib = lib;
        lib.settings.sync.repo_url = self.base.join("remote").display().to_string();
        lib.settings.sync.branch = "main".into();
        Computer { data: self.base.join(name).join("library.json"), lib }
    }

    /// Change the repository as another program would.
    fn by_hand(&self, change: impl Fn(&Path)) {
        let work = self.base.join("by-hand");
        let _ = std::fs::remove_dir_all(&work);
        let git = |dir: &Path, args: &[&str]| {
            let id = ["-c", "user.name=t", "-c", "user.email=t@t"];
            assert!(Command::new("git").current_dir(dir).args(id).args(args).status().unwrap().success(), "{args:?}");
        };
        let remote = self.base.join("remote").display().to_string();
        git(&self.base, &["clone", "-q", "-b", "main", &remote, "by-hand"]);
        change(&work);
        git(&work, &["add", "-A"]);
        git(&work, &["commit", "-q", "-m", "x"]);
        git(&work, &["push", "-q", "origin", "HEAD:refs/heads/main"]);
    }
}

impl Drop for World {
    fn drop(&mut self) {
        std::env::remove_var("GRASSFIELD_DATA");
        let _ = std::fs::remove_dir_all(&self.base);
    }
}

impl Computer {
    fn here(&self) {
        std::env::set_var("GRASSFIELD_DATA", &self.data);
    }

    fn try_sync(&mut self, mass: Mass) -> Outcome {
        self.here();
        let mut out = run(Input::of(&self.lib, mass));
        if let Some(m) = out.merge.take() {
            apply(&mut self.lib, m);
        }
        out
    }

    fn sync(&mut self) -> String {
        let out = self.try_sync(Mass::Ask);
        assert!(out.ok, "{}", out.message);
        out.message
    }

    fn edit(&mut self, id: u64, text: &str) {
        let n = self.lib.get_mut(id).unwrap();
        n.text = text.into();
        n.modified += 1;
    }

    fn text(&self, id: u64) -> &str {
        &self.lib.get(id).unwrap().text
    }

    fn picture(&mut self, id: u64, name: &str, content: &str) {
        self.here();
        let dir = Library::attachment_dir(id);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(name), content).unwrap();
        let n = self.lib.get_mut(id).unwrap();
        if !n.attachments.iter().any(|a| a.name == name) {
            n.attachments.push(Attachment { name: name.into(), text: String::new(), read: true });
        }
    }

    fn picture_content(&self, id: u64, name: &str) -> Option<String> {
        self.here();
        std::fs::read_to_string(Library::attachment_dir(id).join(name)).ok()
    }
}

/// Two computers that share the same notes.
fn two(w: &World, texts: &[&str]) -> (Computer, Computer, Vec<u64>) {
    let mut a = w.computer("a", Library::default());
    let ids = texts.iter().map(|t| a.lib.new_note(t.to_string())).collect();
    a.sync();
    let mut b = w.computer("b", Library::default());
    b.sync();
    assert_eq!(b.lib.notes.len(), texts.len());
    (a, b, ids)
}

#[test]
fn another_repository_never_erases_notes() {
    let w = World::new("other-repo");
    let (mut a, _, ids) = two(&w, &["# Un", "# Deux"]);
    // an empty repository receives everything
    let second = w.repository("second");
    a.lib.settings.sync.repo_url = second.display().to_string();
    a.sync();
    assert!(ids.iter().all(|id| a.lib.get(*id).is_some_and(|n| !n.trashed)));
    // one that holds other notes: both sets are kept
    let mut c = w.computer("c", Library::default());
    c.lib.settings.sync.repo_url = w.repository("third").display().to_string();
    c.lib.new_note("# Trois".into());
    c.sync();
    a.lib.settings.sync.repo_url = c.lib.settings.sync.repo_url.clone();
    a.sync();
    assert_eq!(a.lib.notes.iter().filter(|n| !n.trashed).count(), 3);
    c.sync();
    assert_eq!(c.lib.notes.len(), 3);
    // another branch of the same repository is another place too
    a.lib.settings.sync.branch = "autre".into();
    a.sync();
    assert_eq!(a.lib.notes.iter().filter(|n| !n.trashed).count(), 3);
}

#[test]
fn a_repository_made_again_receives_the_notes_again() {
    let w = World::new("made-again");
    let (mut a, mut b, _) = two(&w, &["# Un", "# Deux"]);
    std::fs::remove_dir_all(w.base.join("remote")).unwrap();
    w.repository("remote");
    a.sync();
    b.sync();
    for c in [&a, &b] {
        assert_eq!(c.lib.notes.iter().filter(|n| !n.trashed).count(), 2);
    }
}

#[test]
fn an_interrupted_sync_does_not_block_the_next() {
    let w = World::new("interrupted");
    let (mut a, mut b, ids) = two(&w, &["# Un"]);
    b.edit(ids[0], "# Un\nde B");
    b.sync();
    // a killed git leaves its lock and half of its work
    a.here();
    let repo = crate::sync::repo_dir();
    let lock = std::fs::File::create(repo.join(".git/index.lock")).unwrap();
    lock.set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(60)).unwrap();
    std::fs::write(repo.join("notes/999-rien.md"), "à moitié écrit").unwrap();
    std::fs::write(repo.join("README.md"), "modifié").unwrap();
    a.sync();
    assert_eq!(a.text(ids[0]), "# Un\nde B");
    // a damaged copy is made again
    std::fs::write(repo.join(".git/HEAD"), "???").unwrap();
    std::fs::write(repo.join(".git/config"), "[core\n").unwrap();
    a.edit(ids[0], "# Un\nde A");
    a.sync();
    b.sync();
    assert_eq!(b.text(ids[0]), "# Un\nde A");
}

#[test]
fn a_note_changed_on_both_sides_is_kept_twice() {
    let w = World::new("both");
    let (mut a, mut b, ids) = two(&w, &["# Recette\noriginal", "# Autre"]);
    a.picture(ids[0], "p.png", "photo de A");
    a.edit(ids[0], "# Recette\nde A\n![](p.png)");
    a.sync();
    b.picture(ids[0], "p.png", "photo de B");
    b.edit(ids[0], "# Recette\nde B\n![](p.png)");
    b.lib.get_mut(ids[0]).unwrap().modified += 100;
    let said = b.sync();
    assert!(said.contains("deux côtés") || said.contains("both"), "{said}");
    a.sync();
    for c in [&a, &b] {
        assert_eq!(c.lib.notes.len(), 3, "the version that lost is a note of its own");
        assert!(c.text(ids[0]).contains("de B"));
        assert_eq!(c.picture_content(ids[0], "p.png").as_deref(), Some("photo de B"));
        let other = c.lib.notes.iter().find(|n| n.text.contains("de A")).unwrap();
        assert!(other.title().starts_with("Recette ("), "{}", other.title());
        assert_eq!(c.picture_content(other.id, "p.png").as_deref(), Some("photo de A"));
    }
    // and it stops there
    for _ in 0..2 {
        a.sync();
        b.sync();
    }
    assert_eq!((a.lib.notes.len(), b.lib.notes.len()), (3, 3));
}

#[test]
fn pinning_here_and_writing_there_are_both_kept() {
    let w = World::new("state");
    let (mut a, mut b, ids) = two(&w, &["# Un"]);
    a.lib.get_mut(ids[0]).unwrap().set_state(|n| n.pinned = true);
    a.sync();
    b.edit(ids[0], "# Un\nplus");
    b.sync();
    a.sync();
    for c in [&a, &b] {
        assert!(c.lib.get(ids[0]).unwrap().pinned);
        assert_eq!(c.text(ids[0]), "# Un\nplus");
        assert_eq!(c.lib.notes.len(), 1);
    }
}

#[test]
fn pins_set_by_an_older_version_are_kept() {
    let w = World::new("old-state");
    let (mut a, mut b, ids) = two(&w, &["# Un", "# Deux"]);
    // version 1.0.0 did not note when a note was pinned or put in the trash
    a.lib.get_mut(ids[0]).unwrap().pinned = true;
    b.lib.get_mut(ids[1]).unwrap().trashed = true;
    a.sync();
    b.sync();
    a.sync();
    for c in [&a, &b] {
        assert!(c.lib.get(ids[0]).unwrap().pinned && c.lib.get(ids[1]).unwrap().trashed);
    }
    // from now on the last change wins
    b.lib.get_mut(ids[0]).unwrap().set_state(|n| n.pinned = false);
    b.sync();
    a.sync();
    assert!(!a.lib.get(ids[0]).unwrap().pinned);
}

#[test]
fn erased_notes_go_through_the_trash() {
    let w = World::new("erased");
    let (mut a, mut b, ids) = two(&w, &["# Un", "# Deux", "# Trois", "# Quatre", "# Cinq"]);
    a.here();
    a.lib.erase(|n| n.id == ids[0] || n.id == ids[1]);
    a.sync();
    b.edit(ids[1], "# Deux\nmodifiée sur B");
    b.sync();
    // erased there: in the trash here; edited here in the meantime: kept
    assert!(b.lib.get(ids[0]).unwrap().trashed);
    assert!(!b.lib.get(ids[1]).unwrap().trashed);
    a.sync();
    assert!(a.lib.get(ids[0]).is_none(), "a note in the trash there does not come back here");
    assert!(a.text(ids[1]).contains("modifiée sur B"));
    // taken out of the trash, it is a note like any other
    b.lib.get_mut(ids[0]).unwrap().set_state(|n| n.trashed = false);
    b.sync();
    a.sync();
    assert!(!a.lib.get(ids[0]).unwrap().trashed);
}

#[test]
fn many_notes_erased_at_once_are_confirmed_first() {
    let w = World::new("mass");
    let (mut a, mut b, _) = two(&w, &["# 1", "# 2", "# 3", "# 4"]);
    a.here();
    a.lib.erase(|n| n.text != "# 1");
    a.sync();
    let out = b.try_sync(Mass::Ask);
    assert_eq!((out.ok, out.ask), (false, Some(3)));
    assert!(b.lib.notes.iter().all(|n| !n.trashed), "nothing changes before the answer");
    // refused: they are sent back
    let out = b.try_sync(Mass::Refuse);
    assert!(out.ok, "{}", out.message);
    a.sync();
    assert_eq!(a.lib.notes.len(), 4);
    // accepted: they go to the trash
    a.here();
    a.lib.erase(|n| n.text != "# 1");
    a.sync();
    assert!(b.try_sync(Mass::Accept).ok);
    assert_eq!(b.lib.notes.iter().filter(|n| n.trashed).count(), 3);
}

/// The repository was emptied and the answer is to keep the notes: those of the trash too.
#[test]
fn notes_of_the_trash_are_kept_and_sent_again() {
    let w = World::new("trash-kept");
    let (mut a, _, ids) = two(&w, &["# 1", "# 2", "# 3", "# 4"]);
    a.picture(ids[0], "p.png", "photo");
    for id in &ids[..3] {
        a.lib.get_mut(*id).unwrap().set_state(|n| n.trashed = true);
    }
    a.sync();
    a.lib.save().unwrap();
    w.by_hand(|dir| {
        std::fs::remove_dir_all(dir.join("notes")).unwrap();
        std::fs::remove_dir_all(dir.join("attachments")).unwrap();
    });
    // one note is shown and three are in the trash: the question is about the four
    let out = a.try_sync(Mass::Ask);
    assert_eq!((out.ok, out.ask), (false, Some(4)), "{}", out.message);
    assert!(out.message.contains("4 notes sur 4") || out.message.contains("4 notes out of 4"), "{}", out.message);
    let out = a.try_sync(Mass::Refuse);
    assert!(out.ok, "{}", out.message);
    a.lib.save().unwrap();
    let whole =
        |lib: &Library| ids.iter().enumerate().all(|(k, id)| lib.get(*id).is_some_and(|n| n.trashed == (k < 3)));
    assert!(whole(&a.lib) && a.lib.erasing.is_empty());
    assert_eq!(a.picture_content(ids[0], "p.png").as_deref(), Some("photo"));
    // in the daily copy too
    let copy = std::fs::read_dir(a.data.with_file_name("copies")).unwrap().flatten().next().unwrap();
    assert!(ids.iter().all(|id| Library::parse(&std::fs::read(copy.path()).unwrap()).unwrap().get(*id).is_some()));
    // and in the repository
    let mut c = w.computer("c", Library::default());
    c.sync();
    assert!(whole(&c.lib));
    assert_eq!(c.picture_content(ids[0], "p.png").as_deref(), Some("photo"));
}

/// Many notes gone from the repository are asked about however full the trash is.
#[test]
fn a_full_trash_does_not_hide_the_notes_that_are_gone() {
    let w = World::new("trash-full");
    let texts: Vec<String> = (1..=12).map(|n| format!("# {n}")).collect();
    let (mut a, mut b, ids) = two(&w, &texts.iter().map(String::as_str).collect::<Vec<_>>());
    for id in &ids[4..] {
        a.lib.get_mut(*id).unwrap().set_state(|n| n.trashed = true);
    }
    a.sync();
    b.sync();
    a.here();
    a.lib.erase(|n| ids[..3].contains(&n.id));
    a.sync();
    assert_eq!(b.try_sync(Mass::Ask).ask, Some(3));
}

/// "Put them in the trash" erases none of those that are there already, nor sends them back.
#[test]
fn notes_put_in_the_trash_after_the_question_stay_there() {
    let w = World::new("trash-accepted");
    let (mut a, _, ids) = two(&w, &["# 1", "# 2", "# 3", "# 4"]);
    a.lib.get_mut(ids[0]).unwrap().set_state(|n| n.trashed = true);
    a.sync();
    w.by_hand(|dir| std::fs::remove_dir_all(dir.join("notes")).unwrap());
    assert_eq!(a.try_sync(Mass::Ask).ask, Some(4));
    assert!(a.try_sync(Mass::Accept).ok);
    a.sync();
    assert!(ids.iter().all(|id| a.lib.get(*id).is_some_and(|n| n.trashed)));
    assert!(a.lib.erasing.is_empty());
    let mut c = w.computer("c", Library::default());
    c.sync();
    assert!(ids.iter().all(|id| c.lib.get(*id).is_none()));
}

/// A picture redrawn here while the one of the repository was on its way is kept, and sent
/// by the next sync, with the new date that a sketch gives to its note or without.
#[cfg(unix)]
#[test]
fn a_picture_redrawn_during_a_sync_is_kept() {
    use std::os::unix::fs::PermissionsExt;
    for dated in [false, true] {
        let w = World::new("redrawn");
        let (mut a, mut b, ids) = two(&w, &["# Un", "# Deux"]);
        a.picture(ids[0], "s.png", "dessin");
        a.sync();
        b.sync();
        b.picture(ids[0], "s.png", "dessin de B");
        b.edit(ids[0], "# Un\nde B");
        b.sync();
        // the repository runs this while A sends its notes, after they were compared
        a.here();
        let here = Library::attachment_dir(ids[0]).join("s.png");
        let hook = w.base.join("remote/hooks/post-receive");
        std::fs::create_dir_all(hook.parent().unwrap()).unwrap();
        std::fs::write(&hook, format!("#!/bin/sh\nprintf redessiné > '{}'\nrm \"$0\"\n", here.display())).unwrap();
        std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap();
        a.edit(ids[1], "# Deux\nde A");
        let out = run(Input::of(&a.lib, Mass::Ask));
        assert!(!hook.exists(), "the sync sent something");
        if dated {
            a.lib.get_mut(ids[0]).unwrap().modified += 5;
        }
        apply(&mut a.lib, out.merge.unwrap());
        assert_eq!(a.picture_content(ids[0], "s.png").as_deref(), Some("redessiné"));
        a.sync();
        b.sync();
        for c in [&a, &b] {
            assert!(c.text(ids[0]).contains("de B"), "{dated}");
            assert_eq!(c.picture_content(ids[0], "s.png").as_deref(), Some("redessiné"), "{dated}");
        }
    }
}

#[test]
fn documents_are_added_and_removed_on_both_sides() {
    let w = World::new("documents");
    let (mut a, mut b, ids) = two(&w, &["# Un"]);
    let id = ids[0];
    a.picture(id, "a.png", "A");
    a.sync();
    b.picture(id, "b.png", "B");
    b.sync();
    a.sync();
    for c in [&a, &b] {
        assert_eq!(c.picture_content(id, "a.png").as_deref(), Some("A"));
        assert_eq!(c.picture_content(id, "b.png").as_deref(), Some("B"));
    }
    // redrawn on one side: the new picture goes everywhere
    a.picture(id, "a.png", "A recadrée");
    a.sync();
    b.sync();
    assert_eq!(b.picture_content(id, "a.png").as_deref(), Some("A recadrée"));
    // removed on one side: gone everywhere, and it does not come back
    b.here();
    b.lib.get_mut(id).unwrap().attachments.retain(|x| x.name != "a.png");
    crate::sync::remove_document(id, "a.png");
    b.sync();
    a.sync();
    b.sync();
    for c in [&a, &b] {
        assert_eq!(c.picture_content(id, "a.png"), None);
        assert_eq!(c.lib.get(id).unwrap().attachments.len(), 1);
    }
}

#[test]
fn a_damaged_file_erases_nothing() {
    let w = World::new("damaged");
    let (mut a, mut b, ids) = two(&w, &["# Un", "# Deux"]);
    w.by_hand(|dir| {
        for e in std::fs::read_dir(dir.join("notes")).unwrap().flatten() {
            if e.file_name().to_string_lossy().starts_with(&ids[0].to_string()) {
                std::fs::write(e.path(), "<<<<<<< conflit").unwrap();
            }
        }
        std::fs::write(dir.join("notes/lisez-moi.md"), "à moi").unwrap();
    });
    let said = a.sync();
    assert!(said.contains(&ids[0].to_string()), "the file is named: {said}");
    b.sync();
    for c in [&a, &b] {
        assert_eq!(c.text(ids[0]), "# Un");
        assert!(!c.lib.get(ids[0]).unwrap().trashed);
    }
    // the damaged file is kept aside, somebody's own file is not touched
    a.here();
    let repo = crate::sync::repo_dir();
    assert_eq!(std::fs::read_dir(repo.join("illisible")).unwrap().count(), 1);
    assert_eq!(std::fs::read_to_string(repo.join("notes/lisez-moi.md")).unwrap(), "à moi");
}

/// A note of the repository that cannot be read is not a deleted note, and what somebody put
/// in the repository by hand is not removed.
#[test]
fn an_unreadable_note_of_the_repository_is_deleted_nowhere() {
    let w = World::new("unread");
    let mut a = w.computer("a", Library::default());
    for n in 0..6 {
        a.lib.new_note(format!("# Note {n}"));
    }
    a.sync();
    let count = a.lib.notes.len();
    let notes = |dir: &Path| {
        let names = std::fs::read_dir(dir.join("notes")).unwrap().flatten();
        names.map(|e| e.file_name().to_string_lossy().to_string()).collect::<Vec<_>>()
    };
    // somebody breaks a note on the server, writes their own presentation, and adds a file
    w.by_hand(|dir| {
        std::fs::write(dir.join("notes").join(&notes(dir)[0]), "sans en-tête").unwrap();
        std::fs::write(dir.join("notes/idee.md"), "# Une idée").unwrap();
        std::fs::write(dir.join("README.md"), "Mon dépôt").unwrap();
    });
    // no note is lost here, and the files are all still there
    for _ in 0..2 {
        let said = a.sync();
        assert_eq!((a.lib.notes.len(), a.lib.count(&Filter::Trash)), (count, 0), "{said}");
    }
    w.by_hand(|dir| {
        assert_eq!(notes(dir).len(), count + 1);
        assert_eq!(std::fs::read_dir(dir.join("illisible")).unwrap().count(), 1);
        assert_eq!(std::fs::read_to_string(dir.join("notes/idee.md")).unwrap(), "# Une idée");
        assert_eq!(std::fs::read_to_string(dir.join("README.md")).unwrap(), "Mon dépôt");
        std::fs::write(dir.join("vu"), "").unwrap();
    });
}

/// A note lost with a damaged library was not erased by the person: the repository gives it
/// back, instead of losing it too.
#[test]
fn notes_lost_with_a_damaged_library_come_back_from_the_repository() {
    let w = World::new("lost");
    let mut a = w.computer("a", Library::default());
    let ids: Vec<u64> = (0..6).map(|n| a.lib.new_note(format!("# Note {n}"))).collect();
    a.sync();
    a.lib.save().unwrap();
    // the end of the file is gone, and so are the copies
    let json = std::fs::read(&a.data).unwrap();
    let cut = json.windows(6).position(|x| x == b"Note 3").unwrap();
    std::fs::write(&a.data, &json[..cut]).unwrap();
    std::fs::remove_dir_all(a.data.with_file_name("copies")).unwrap();
    let Loaded::Unreadable(d) = Library::load() else { panic!("read as a good library") };
    let mut a = w.computer("a", d.found.unwrap());
    assert_eq!(a.lib.notes.len(), 3);
    a.sync();
    assert!(ids.iter().all(|id| a.lib.get(*id).is_some_and(|n| !n.trashed)));
    // the same with a copy that knows of the last sync: one note is missing from it
    a.lib.save().unwrap();
    let mut old = a.lib.clone();
    old.notes.retain(|n| n.id != ids[5]);
    std::fs::write(&a.data, [0; 64]).unwrap();
    for e in std::fs::read_dir(a.data.with_file_name("copies")).unwrap().flatten() {
        std::fs::write(e.path(), serde_json::to_vec(&old).unwrap()).unwrap();
    }
    let Loaded::Unreadable(d) = Library::load() else { panic!("read as a good library") };
    let mut a = w.computer("a", d.found.unwrap());
    assert_eq!(a.lib.notes.len(), 5);
    a.sync();
    assert!(ids.iter().all(|id| a.lib.get(*id).is_some_and(|n| !n.trashed)));
}

#[test]
fn the_examples_of_a_second_computer_are_not_sent() {
    let w = World::new("examples");
    let mut a = w.computer("a", Library::sample());
    a.lib.new_note("# À moi".into());
    a.sync();
    let count = a.lib.notes.len();
    let mut b = w.computer("b", Library::sample());
    b.sync();
    a.sync();
    assert_eq!(a.lib.notes.len(), count, "no second set of examples");
    // nor those of version 1.1, written with typed apostrophes and spaces
    let mut old = Library::sample();
    for n in &mut old.notes {
        n.text = n.text.replace('’', "'").replace('\u{a0}', " ");
    }
    let mut c = w.computer("c", old);
    c.sync();
    a.sync();
    assert_eq!(a.lib.notes.len(), count, "no third set of examples");
}

/// Another computer sent its notes between our reading and our sending: tried again.
#[cfg(unix)]
#[test]
fn a_refused_sending_is_tried_again() {
    use std::os::unix::fs::PermissionsExt;
    let w = World::new("refused");
    let (mut a, mut b, ids) = two(&w, &["# Un"]);
    let hook = w.base.join("remote/hooks/pre-receive");
    std::fs::create_dir_all(hook.parent().unwrap()).unwrap();
    std::fs::write(&hook, "#!/bin/sh\n[ -e refused ] && exit 0\ntouch refused\nexit 1\n").unwrap();
    std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap();
    a.edit(ids[0], "# Un\nplus");
    a.sync();
    assert!(w.base.join("remote/refused").exists());
    b.sync();
    assert_eq!(b.text(ids[0]), "# Un\nplus");
}

#[test]
fn what_is_written_during_a_sync_is_kept() {
    let w = World::new("during");
    let (mut a, mut b, ids) = two(&w, &["# Un", "# Deux"]);
    b.edit(ids[0], "# Un\nde B");
    b.sync();
    a.here();
    let out = run(Input::of(&a.lib, Mass::Ask));
    a.edit(ids[0], "# Un\nécrit pendant la synchronisation");
    a.lib.erase(|n| n.id == ids[1]);
    let added = a.lib.new_note("# Neuve".into());
    apply(&mut a.lib, out.merge.unwrap());
    assert!(a.text(ids[0]).contains("pendant"));
    assert!(a.lib.get(ids[1]).is_none() && a.lib.get(added).is_some());
    a.sync();
    // both versions of the first note exist, the second one is gone
    assert!(a.lib.notes.iter().any(|n| n.text.contains("de B")));
    assert!(a.lib.notes.iter().any(|n| n.text.contains("pendant")));
    b.sync();
    assert!(b.lib.get(ids[1]).is_none_or(|n| n.trashed));
    assert!(b.lib.get(added).is_some());
}

#[test]
fn a_dead_or_missing_repository_is_said_and_changes_nothing() {
    let w = World::new("missing");
    let (mut a, _, _) = two(&w, &["# Un"]);
    std::fs::remove_dir_all(w.base.join("remote")).unwrap();
    let out = a.try_sync(Mass::Ask);
    assert!(!out.ok && !out.message.is_empty() && out.ask.is_none());
    assert_eq!(a.lib.notes.iter().filter(|n| !n.trashed).count(), 1);
}
