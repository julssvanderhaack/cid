//! Medir dónde se va el tiempo de cada fotograma, solo con `CID_PROF=1`:
//! cada dos segundos escribe en la salida de errores lo que más ha tardado.
//! `let _t = prof::t("nombre");` mide hasta el final del bloque.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

pub fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("CID_PROF").is_some())
}

thread_local! {
    static STATS: RefCell<(Instant, HashMap<&'static str, (Duration, u32, Duration)>)> = RefCell::new((Instant::now(), HashMap::new()));
}

pub struct Timer(Option<(&'static str, Instant)>);

pub fn t(name: &'static str) -> Timer {
    Timer(on().then(|| (name, Instant::now())))
}

impl Drop for Timer {
    fn drop(&mut self) {
        let Some((name, at)) = self.0 else { return };
        let d = at.elapsed();
        STATS.with(|s| {
            let mut s = s.borrow_mut();
            let e = s.1.entry(name).or_default();
            e.0 += d;
            e.1 += 1;
            e.2 = e.2.max(d);
            if s.0.elapsed() > Duration::from_secs(2) {
                let mut v: Vec<_> = s.1.drain().collect();
                v.sort_by_key(|(_, (total, ..))| std::cmp::Reverse(*total));
                eprintln!("---- cid prof ----");
                for (n, (tot, c, max)) in v.iter().take(14) {
                    eprintln!(
                        "{n:<24} total {:>7.1} ms  x{c:<5} media {:>6.2} ms  máx {:>6.2} ms",
                        tot.as_secs_f64() * 1e3,
                        tot.as_secs_f64() * 1e3 / *c as f64,
                        max.as_secs_f64() * 1e3
                    );
                }
                s.0 = Instant::now();
            }
        });
    }
}
