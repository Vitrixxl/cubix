//! What a page asks to be done after a message, as iced's `Task` was: nothing, a message at once, or work run away
//! from the interface whose result comes back as a message. The app runs them (`App::run`).

/// Work to run on a thread of its own (`ctx::spawn`).
pub type Work<T> = Box<dyn FnOnce() -> T + Send>;

pub enum Job<M> {
    Done(M),
    Work(Work<M>),
    /// Text for the clipboard.
    Copy(String),
}

pub struct Task<M>(pub Vec<Job<M>>);

impl<M: Send + 'static> Task<M> {
    pub fn none() -> Self { Task(Vec::new()) }

    pub fn done(m: M) -> Self { Task(vec![Job::Done(m)]) }

    pub fn perform<T: Send + 'static>(work: Work<T>, f: impl FnOnce(T) -> M + Send + 'static) -> Self { Task(vec![Job::Work(Box::new(move || f(work())))]) }

    pub fn copy(text: String) -> Self { Task(vec![Job::Copy(text)]) }

    pub fn batch(tasks: impl IntoIterator<Item = Task<M>>) -> Self { Task(tasks.into_iter().flat_map(|t| t.0).collect()) }

    pub fn map<N: Send + 'static>(self, f: impl Fn(M) -> N + Clone + Send + 'static) -> Task<N> {
        Task(self.0.into_iter().map(|job| match job {
            Job::Done(m) => Job::Done(f(m)),
            Job::Copy(text) => Job::Copy(text),
            Job::Work(w) => {
                let f = f.clone();
                Job::Work(Box::new(move || f(w())))
            }
        }).collect())
    }
}

/// The keys, as iced named them: what the pages match on.
pub mod keyboard {
    #[derive(Clone, Debug, PartialEq)]
    pub enum Event {
        KeyPressed { key: Key, modifiers: Modifiers, repeat: bool },
        KeyReleased { key: Key },
    }

    #[derive(Clone, Copy, Debug, PartialEq, Default)]
    pub struct Modifiers {
        pub command: bool,
        pub alt: bool,
    }

    impl Modifiers {
        pub fn command(&self) -> bool { self.command }
        pub fn alt(&self) -> bool { self.alt }
    }

    #[derive(Clone, Debug, PartialEq)]
    pub enum Key {
        Named(key::Named),
        Character(String),
    }

    pub mod key {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum Named {
            Space,
            Escape,
            Enter,
            Backspace,
            ArrowLeft,
            ArrowRight,
            ArrowUp,
            ArrowDown,
            BrowserBack,
        }
    }

    /// egui's key as one of these.
    pub fn of(k: egui::Key) -> Key {
        use egui::Key as E;
        use key::Named as N;
        match k {
            E::Space => Key::Named(N::Space),
            E::Escape => Key::Named(N::Escape),
            E::Enter => Key::Named(N::Enter),
            E::Backspace => Key::Named(N::Backspace),
            E::ArrowLeft => Key::Named(N::ArrowLeft),
            E::ArrowRight => Key::Named(N::ArrowRight),
            E::ArrowUp => Key::Named(N::ArrowUp),
            E::ArrowDown => Key::Named(N::ArrowDown),
            E::BrowserBack => Key::Named(N::BrowserBack),
            other => Key::Character(other.symbol_or_name().to_lowercase()),
        }
    }
}
