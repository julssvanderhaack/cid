//! Un commit por cada turno bueno del agente, en una rama aparte
//! (`cid/<la tuya>`). Se hace con los objetos de git, sin cambiar de rama ni
//! tocar tu rama, tus ficheros ni lo que tengas preparado: la foto del punto
//! de control (`checkpoint.rs`) ya es un árbol y solo falta ponerle mensaje.

use crate::git::git;
use std::path::{Path, PathBuf};

/// Lo que ha cambiado en un fichero: líneas de más y de menos.
#[derive(Clone, Debug, PartialEq)]
pub struct Changed {
    pub path: PathBuf,
    pub plus: usize,
    pub minus: usize,
    pub gone: bool,
}

fn line(dir: &Path, args: &[&str]) -> Result<String, String> {
    git(dir, args).map(|s| s.trim().to_string())
}

/// Lo que va de una foto a otra, desde `dir` (la raíz del proyecto).
pub fn changed(dir: &Path, from: &str, to: &str) -> Result<Vec<Changed>, String> {
    let nums = git(dir, &["diff-tree", "-r", "-z", "--numstat", "--no-renames", "--relative", from, to, "--", "."])?;
    let gone = git(dir, &["diff-tree", "-r", "-z", "--name-only", "--diff-filter=D", "--no-renames", "--relative", from, to, "--", "."])?;
    let gone: Vec<&str> = gone.split('\0').collect();
    Ok(nums
        .split('\0')
        .filter_map(|l| {
            let mut p = l.splitn(3, '\t');
            let (a, b, f) = (p.next()?, p.next()?, p.next()?);
            Some(Changed { path: f.into(), plus: a.parse().unwrap_or(0), minus: b.parse().unwrap_or(0), gone: gone.contains(&f) })
        })
        .collect())
}

/// La rama donde se guardan los turnos de la de ahora.
pub fn branch(dir: &Path) -> String {
    format!("cid/{}", line(dir, &["symbolic-ref", "--short", "-q", "HEAD"]).unwrap_or_else(|_| "suelto".into()))
}

/// Guarda la foto `now` en esa rama. Si al empezar el turno (`from`) había
/// algo tuyo sin guardar en un commit, va antes en el suyo, para que no
/// parezca del agente. Devuelve el commit, o nada si ya estaba guardado.
pub fn save(dir: &Path, from: Option<&str>, now: &str, msg: &str, before: &str) -> Result<Option<String>, String> {
    let name = format!("refs/heads/{}", branch(dir));
    let commit = |r: &str| line(dir, &["rev-parse", "-q", "--verify", &format!("{r}^{{commit}}")]).ok().filter(|s| !s.is_empty());
    let tree = |c: &str| line(dir, &["rev-parse", &format!("{c}^{{tree}}")]).unwrap_or_default();
    let (head, tip) = (commit("HEAD"), commit(&name));
    let mut parents: Vec<String> = match (&head, &tip) {
        (h, None) => h.iter().cloned().collect(),
        (None, Some(t)) => vec![t.clone()],
        // Ya está todo en tu rama: se empieza de nuevo desde ella.
        (Some(h), Some(t)) if tree(h) == tree(t) => vec![h.clone()],
        (Some(h), Some(t)) if git(dir, &["merge-base", "--is-ancestor", h, t]).is_ok() => vec![t.clone()],
        // Tu rama ha avanzado por su cuenta: las dos son de donde se viene.
        (Some(h), Some(t)) => vec![t.clone(), h.clone()],
    };
    let put = |parents: &mut Vec<String>, tree_: &str, msg: &str| -> Result<(), String> {
        let mut a = vec!["commit-tree", tree_];
        for p in parents.iter() {
            a.extend(["-p", p]);
        }
        a.extend(["-m", msg]);
        let c = line(dir, &a)?;
        *parents = vec![c];
        Ok(())
    };
    let base = head.as_deref().map(tree).unwrap_or_default();
    let last = tip.as_deref().map(tree).unwrap_or_default();
    if now == base && now == last {
        return Ok(None);
    }
    // Una carpeta recién estrenada no tenía nada tuyo que guardar aparte.
    let blank = |f: &str| parents.is_empty() && line(dir, &["ls-tree", f]).is_ok_and(|l| l.is_empty());
    if let Some(f) = from.filter(|f| *f != base && *f != last && *f != now && !blank(f)) {
        put(&mut parents, f, before)?;
    }
    if now == last && tip.is_some() && parents.len() == 1 && parents[0] == *tip.as_ref().unwrap() {
        return Ok(None);
    }
    put(&mut parents, now, msg)?;
    let new = parents.remove(0);
    // Con lo que había, por si otra ventana la ha movido mientras tanto.
    git(dir, &["update-ref", "-m", "Cid", &name, &new, tip.as_deref().unwrap_or("0000000000000000000000000000000000000000")])?;
    Ok(Some(new))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn un_commit_por_turno() {
        let d = std::env::temp_dir().join(format!("cid-turno-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let d = d.canonicalize().unwrap();
        let run = |a: &[&str]| git(&d, a).unwrap().trim().to_string();
        if git(&d, &["init", "-q", "-b", "main"]).is_err() {
            return;
        }
        run(&["config", "user.email", "x@x"]);
        run(&["config", "user.name", "x"]);
        let w = |t: &str| std::fs::write(d.join("a.txt"), t).unwrap();
        let photo = || crate::checkpoint::take(&d).unwrap().tree;
        w("uno\n");
        run(&["add", "."]);
        run(&["commit", "-qm", "base"]);
        let head = run(&["rev-parse", "HEAD"]);
        // En un repositorio recién estrenado, solo el del turno.
        let n = d.join("nuevo");
        std::fs::create_dir_all(&n).unwrap();
        git(&n, &["init", "-q", "-b", "main"]).unwrap();
        git(&n, &["config", "user.email", "x@x"]).unwrap();
        git(&n, &["config", "user.name", "x"]).unwrap();
        let none = crate::checkpoint::take(&n).unwrap().tree;
        std::fs::write(n.join("a"), "x\n").unwrap();
        save(&n, Some(&none), &crate::checkpoint::take(&n).unwrap().tree, "turno 1", "antes").unwrap();
        assert_eq!(git(&n, &["log", "--format=%s", "cid/main"]).unwrap().trim(), "turno 1");
        std::fs::remove_dir_all(&n).unwrap();
        // Lo del usuario sin commit, y luego lo del agente.
        w("uno\nmío\n");
        let from = photo();
        w("uno\nmío\nagente\n");
        std::fs::write(d.join("ñ.txt"), "x\n").unwrap();
        let now = photo();
        let ch = changed(&d, &from, &now).unwrap();
        assert_eq!(
            ch,
            vec![Changed { path: "a.txt".into(), plus: 1, minus: 0, gone: false }, Changed { path: "ñ.txt".into(), plus: 1, minus: 0, gone: false }]
        );
        let st = run(&["status", "--porcelain"]);
        assert!(save(&d, Some(&from), &now, "turno 1", "antes").unwrap().is_some());
        assert_eq!(run(&["log", "--format=%s", "cid/main"]), "turno 1\nantes\nbase");
        // Ni la rama, ni lo preparado, ni los ficheros se han movido.
        assert_eq!((run(&["rev-parse", "HEAD"]), run(&["status", "--porcelain"]), run(&["symbolic-ref", "--short", "HEAD"])), (head, st, "main".into()));
        // El mismo turno otra vez no repite.
        assert_eq!(save(&d, Some(&now), &now, "turno 1", "antes").unwrap(), None);
        w("uno\nmío\nagente\ndos\n");
        let two = photo();
        save(&d, Some(&now), &two, "turno 2", "antes").unwrap();
        assert_eq!(run(&["log", "--format=%s", "cid/main"]), "turno 2\nturno 1\nantes\nbase");
        // Al juntarlo todo en la rama, el siguiente parte de ella.
        run(&["add", "-A"]);
        run(&["commit", "-qm", "limpio"]);
        w("otra\n");
        save(&d, Some(&two), &photo(), "turno 3", "antes").unwrap();
        assert_eq!(run(&["log", "--format=%s", "cid/main"]), "turno 3\nlimpio\nbase");
        // Y si la rama avanza por otro lado, no se pierde ninguna de las dos.
        run(&["commit", "-qam", "por mi cuenta"]);
        w("otra\nmás\n");
        run(&["commit", "-qam", "y más"]);
        let f = photo();
        w("fin\n");
        save(&d, Some(&f), &photo(), "turno 4", "antes").unwrap();
        let log = run(&["log", "--format=%s", "cid/main"]);
        assert!(log.starts_with("turno 4") && log.contains("turno 3") && log.contains("y más"), "{log}");
        let _ = std::fs::remove_dir_all(&d);
    }
}
