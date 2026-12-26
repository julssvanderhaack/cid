//! Los trabajos en segundo plano que traen un resultado: leer un fichero,
//! preguntar a git, dibujar un PDF… Todos hacen lo mismo y se hace aquí:
//!
//! - **Parar.** Al soltar el `Job` se le pide al hilo que lo deje (`Stop`), y
//!   lo que traiga después se tira.
//! - **Para qué era.** Con él va una clave (el documento y la versión de su
//!   texto, el filtro pedido…): con `take_for` solo se recoge si aún vale.
//! - **Errores.** Si el hilo se cae, llega un `Crashed` en vez de quedarse
//!   esperando para siempre algo que no va a venir.
//! - **Repintar.** Al acabar despierta a la ventana.
//!
//! Y queda apuntado cuánto ha tardado (`diag.rs`). Los que van contando cosas
//! mientras trabajan (una tarea, el agente, un servidor de lenguaje) siguen
//! con su canal.

use crate::diag::{self, End};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender, TryRecvError};
use std::sync::Arc;
use std::time::Instant;

/// Lo que mira el hilo para saber si aún espera alguien lo que está haciendo.
#[derive(Clone, Default)]
pub struct Stop(Arc<AtomicBool>);

impl Stop {
    pub fn asked(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }

    pub fn ask(&self) {
        self.0.store(true, Ordering::Release);
    }

    /// Para las funciones que miran la señal ellas mismas (`ai::run`…).
    pub fn flag(&self) -> &AtomicBool {
        &self.0
    }
}

/// El hilo se ha caído, o no se ha podido ni empezar: qué estaba haciendo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Crashed(pub &'static str);

impl std::fmt::Display for Crashed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} ({})", crate::i18n::tr("Cid ha fallado por dentro haciendo esto"), crate::i18n::tr(self.0))
    }
}

impl From<Crashed> for String {
    fn from(c: Crashed) -> String {
        c.to_string()
    }
}

/// Pide que se pare al soltarlo.
struct Guard(Stop);

impl Drop for Guard {
    fn drop(&mut self) {
        self.0.ask();
    }
}

/// Un trabajo en otro hilo que trae un `T`. `K` dice para qué era.
pub struct Job<T, K = ()> {
    pub key: K,
    name: &'static str,
    rx: Receiver<Result<T, Crashed>>,
    _stop: Guard,
}

/// Por donde contesta quien hace el trabajo. Si se pierde sin contestar, al
/// que espera le llega que se ha caído.
pub struct Reply<T> {
    name: &'static str,
    tx: Sender<Result<T, Crashed>>,
    pub stop: Stop,
    ctx: Option<egui::Context>,
    at: Instant,
}

impl<T> Reply<T> {
    pub fn send(self, v: T) {
        let end = if self.stop.asked() { End::Stopped } else { End::Done };
        self.finish(Ok(v), end);
    }

    fn finish(self, r: Result<T, Crashed>, end: End) {
        diag::job(self.name, self.at.elapsed(), end);
        // Si ya nadie lo espera, ni se manda ni se despierta a la ventana.
        if self.tx.send(r).is_ok() {
            if let Some(ctx) = self.ctx {
                ctx.request_repaint();
            }
        }
    }
}

impl<T: Send + 'static> Job<T> {
    pub fn start(name: &'static str, ctx: &egui::Context, work: impl FnOnce(&Stop) -> T + Send + 'static) -> Self {
        Self::keyed(name, (), ctx, work)
    }
}

impl<T: Send + 'static, K> Job<T, K> {
    /// Con su clave: a qué documento y a qué versión corresponde lo que traiga.
    pub fn keyed(name: &'static str, key: K, ctx: &egui::Context, work: impl FnOnce(&Stop) -> T + Send + 'static) -> Self {
        Self::with(name, key, Some(ctx.clone()), work)
    }

    /// Sin despertar a nadie al acabar: lo recoge quien pase por ahí.
    pub fn quiet(name: &'static str, key: K, work: impl FnOnce(&Stop) -> T + Send + 'static) -> Self {
        Self::with(name, key, None, work)
    }

    /// Despertando a la ventana si se sabe cuál es.
    pub fn with(name: &'static str, key: K, ctx: Option<egui::Context>, work: impl FnOnce(&Stop) -> T + Send + 'static) -> Self {
        let (job, reply) = Self::open(name, key, ctx);
        spawn(name, move || match catch_unwind(AssertUnwindSafe(|| work(&reply.stop))) {
            Ok(v) => reply.send(v),
            Err(_) => reply.finish(Err(Crashed(name)), End::Crashed),
        });
        job
    }
}

impl<T, K> Job<T, K> {
    /// El trabajo y por dónde contestar, para lo que no hace un hilo propio:
    /// una cola que va por orden, un proceso que atiende varias preguntas.
    pub fn open(name: &'static str, key: K, ctx: Option<egui::Context>) -> (Self, Reply<T>) {
        let (tx, rx) = channel();
        let stop = Stop::default();
        let reply = Reply { name, tx, stop: stop.clone(), ctx, at: Instant::now() };
        (Job { key, name, rx, _stop: Guard(stop) }, reply)
    }

    /// Lo que ha traído, si ya ha acabado.
    pub fn poll(&self) -> Option<Result<T, Crashed>> {
        match self.rx.try_recv() {
            Ok(r) => Some(r),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(Err(Crashed(self.name))),
        }
    }

    /// Lo espera (para cuando hay que acabarlo antes de seguir).
    pub fn wait(self) -> Result<T, Crashed> {
        self.rx.recv().unwrap_or(Err(Crashed(self.name)))
    }
}

/// Recoge lo que haya traído el trabajo de un hueco, y lo deja libre.
pub fn take<T, K>(slot: &mut Option<Job<T, K>>) -> Option<(K, Result<T, Crashed>)> {
    let r = slot.as_ref()?.poll()?;
    Some((slot.take()?.key, r))
}

/// Lo mismo, si aún vale: lo que era para otra cosa (otro documento, otra
/// versión del texto) se tira.
pub fn take_for<T, K: PartialEq>(slot: &mut Option<Job<T, K>>, now: &K) -> Option<Result<T, Crashed>> {
    take(slot).filter(|(k, _)| k == now).map(|(_, r)| r)
}

/// Lo mismo cuando el trabajo ya podía fallar: su error, o que se ha caído.
pub fn take_result<T, E: From<Crashed>, K>(slot: &mut Option<Job<Result<T, E>, K>>) -> Option<Result<T, E>> {
    take(slot).map(|(_, r)| flat(r))
}

/// Un trabajo que podía fallar y que además puede haberse caído: un solo error.
pub fn flat<T, E: From<Crashed>>(r: Result<Result<T, E>, Crashed>) -> Result<T, E> {
    match r {
        Ok(r) => r,
        Err(c) => Err(c.into()),
    }
}

/// Los que ya han acabado de una lista (y se quitan de ella).
pub fn drain<T, K>(list: &mut Vec<Job<T, K>>) -> Vec<(K, Result<T, Crashed>)> {
    let mut done = Vec::new();
    let mut i = 0;
    while i < list.len() {
        match list[i].poll() {
            Some(r) => done.push((list.remove(i).key, r)),
            None => i += 1,
        }
    }
    done
}

/// Algo que no trae nada (una copia, una limpieza): no se espera a que acabe,
/// pero si se cae o tarda queda apuntado.
pub fn detach(name: &'static str, work: impl FnOnce() + Send + 'static) {
    spawn(name, move || {
        let at = Instant::now();
        let r = catch_unwind(AssertUnwindSafe(work));
        diag::job(name, at.elapsed(), if r.is_err() { End::Crashed } else { End::Done });
    });
}

/// El hilo, con su nombre. Si el sistema no deja abrir más, no se cae Cid: el
/// trabajo se suelta sin hacer y a quien lo esperaba le llega como `Crashed`.
fn spawn(name: &'static str, run: impl FnOnce() + Send + 'static) {
    if std::thread::Builder::new().name(name.to_string()).spawn(run).is_err() {
        diag::job(name, std::time::Duration::ZERO, End::Crashed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn until<R>(mut f: impl FnMut() -> Option<R>) -> R {
        let t = Instant::now();
        loop {
            if let Some(r) = f() {
                return r;
            }
            assert!(t.elapsed() < Duration::from_secs(5), "no ha llegado nada");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn trae_lo_suyo_y_deja_el_hueco() {
        let ctx = egui::Context::default();
        let mut slot = Some(Job::keyed("prueba", (7u64, 1u64), &ctx, |_| 42));
        let (k, r) = until(|| take(&mut slot));
        assert_eq!((k, r), ((7, 1), Ok(42)));
        assert!(slot.is_none());
        assert!(take(&mut slot).is_none());
    }

    /// Lo que se pidió para una versión de antes no se da por bueno.
    #[test]
    fn lo_de_otra_version_se_tira() {
        let ctx = egui::Context::default();
        let mut slot = Some(Job::keyed("prueba", 1u64, &ctx, |_| "viejo"));
        let t = Instant::now();
        while slot.is_some() && t.elapsed() < Duration::from_secs(5) {
            assert_eq!(take_for(&mut slot, &2), None);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(slot.is_none());
        let mut slot = Some(Job::keyed("prueba", 2u64, &ctx, |_| "nuevo"));
        assert_eq!(until(|| take_for(&mut slot, &2)), Ok("nuevo"));
    }

    /// Un hilo que se cae deja un error, y no el hueco ocupado para siempre.
    #[test]
    fn si_se_cae_se_sabe() {
        let ctx = egui::Context::default();
        let quiet = std::panic::take_hook();
        std::panic::set_hook(Box::new(|_| {}));
        let mut slot: Option<Job<Result<u8, String>>> = Some(Job::start("prueba que se cae", &ctx, |_| panic!("a propósito")));
        let r = until(|| take_result(&mut slot));
        std::panic::set_hook(quiet);
        assert!(r.unwrap_err().contains("prueba que se cae"));
        assert!(slot.is_none());
        let runs = diag::jobs();
        let s = runs.iter().find(|j| j.name == "prueba que se cae").unwrap();
        assert_eq!((s.runs, s.crashed), (1, 1));
    }

    #[test]
    fn al_soltarlo_se_para() {
        let ctx = egui::Context::default();
        let (tx, rx) = channel();
        let j = Job::start("prueba", &ctx, move |stop| {
            while !stop.asked() {
                std::thread::sleep(Duration::from_millis(2));
            }
            let _ = tx.send(());
        });
        assert!(j.poll().is_none());
        drop(j);
        rx.recv_timeout(Duration::from_secs(5)).expect("el hilo no se ha enterado");
    }

    /// Una cola que se cierra sin contestar no deja a nadie esperando.
    #[test]
    fn quien_atiende_a_varios() {
        let (j, reply) = Job::<u8, &str>::open("prueba", "a", None);
        assert!(j.poll().is_none());
        reply.send(3);
        assert_eq!((j.key, j.wait()), ("a", Ok(3)));
        let (j, reply) = Job::<u8, &str>::open("prueba", "b", None);
        drop(reply);
        assert_eq!(j.poll(), Some(Err(Crashed("prueba"))));
        let (j, reply) = Job::<u8, &str>::open("prueba", "c", None);
        drop(j);
        assert!(reply.stop.asked());
    }

    #[test]
    fn una_lista_se_vacia_segun_acaban() {
        let ctx = egui::Context::default();
        let mut list: Vec<Job<usize, usize>> = (0..6).map(|i| Job::keyed("prueba", i, &ctx, move |_| i * 2)).collect();
        let mut got = Vec::new();
        until(|| {
            got.extend(drain(&mut list));
            list.is_empty().then_some(())
        });
        got.sort_by_key(|g| g.0);
        assert_eq!(got, (0..6).map(|i| (i, Ok(i * 2))).collect::<Vec<_>>());
    }
}
