//! Les dépôts récents, proposés à l'ouverture de rewind.

mod common;

use std::fs;

use common::*;
use rewind_core::RecentRepos;

#[test]
fn le_plus_recent_en_premier_sans_doublon() {
    let config = temp_dir("recentsconfig");
    let a = temp_dir("recent-a");
    let b = temp_dir("recent-b");

    let mut recents = RecentRepos::load(&config);
    recents.remember(&a).unwrap();
    recents.remember(&b).unwrap();
    recents.remember(&a).unwrap();
    assert_eq!(recents.list(), [a.clone(), b.clone()]);

    // Retenu d'une fois sur l'autre.
    assert_eq!(RecentRepos::load(&config).list(), [a.clone(), b.clone()]);

    // Un dossier supprimé disparaît de la liste.
    fs::remove_dir_all(&b).unwrap();
    assert_eq!(RecentRepos::load(&config).list(), std::slice::from_ref(&a));

    for dir in [config, a] {
        cleanup(dir);
    }
}

#[test]
fn au_plus_dix_depots() {
    let config = temp_dir("recentsmax");
    let mut recents = RecentRepos::load(&config);
    let dirs: Vec<_> = (0..12)
        .map(|i| temp_dir(&format!("recentmax-{i}")))
        .collect();
    for dir in &dirs {
        recents.remember(dir).unwrap();
    }
    let list = recents.list();
    assert_eq!(list.len(), 10);
    assert_eq!(list[0], dirs[11], "le dernier ouvert est en tête");
    for dir in dirs.into_iter().chain([config]) {
        cleanup(dir);
    }
}
