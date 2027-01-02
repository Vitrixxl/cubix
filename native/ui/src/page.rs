//! What a page gives the shell: its title, its pages (tabs), the tools at the top right, its body, its drawer and
//! what floats over the window. The shell lays them out the same way everywhere: on the desktop the rail, the sheet
//! and the drawer; on a phone the sheet, the row under the thumb and a sheet rising from the bottom. Under all of it stands
//! the page's colour, as high as the page asks (`block`).
//!
//! Each part is a `Piece`: what draws it into the room the shell gives, pushing the messages of what was pressed.
use egui::Ui;

pub type Piece<'a, M> = Box<dyn FnOnce(&mut Ui, &mut Vec<M>) + 'a>;

/// A piece from a closure.
pub fn piece<'a, M>(f: impl FnOnce(&mut Ui, &mut Vec<M>) + 'a) -> Piece<'a, M> { Box::new(f) }

/// A piece whose messages are turned into others.
pub fn map_piece<'a, M: 'a, N: 'a>(p: Piece<'a, M>, f: impl Fn(M) -> N + 'a) -> Piece<'a, N> {
    Box::new(move |ui, out| {
        let mut inner = Vec::new();
        p(ui, &mut inner);
        out.extend(inner.into_iter().map(f));
    })
}

pub struct Drawer<'a, M> {
    /// Whether it asks for more room than the usual pane (on the desktop): what it shows is seen better large.
    pub wide: bool,
    /// Whether it is open: the shell keeps drawing a closing drawer until it is gone.
    pub open: bool,
    /// What it shows: another pane of it slides in.
    pub key: String,
    pub title: String,
    pub sub: Option<String>,
    pub back: Option<M>,
    /// What a phone's sheet comes out of, when the page shows it (`lifted`).
    pub from: Option<egui::Id>,
    pub close: M,
    pub body: Piece<'a, M>,
}

pub struct View<'a, M> {
    pub title: String,
    /// What stands in the title's place, when the page has something better to say there.
    pub lead: Option<Piece<'a, M>>,
    pub tabs: Vec<(String, M, bool)>,
    /// What a phone's page shows, one or the other, chosen right over its dock.
    pub panes: Vec<(String, M, bool)>,
    /// What a phone's menu shows of each of them, asked for while it is open.
    pub faces: Option<Box<dyn FnOnce() -> Vec<crate::faces::Face> + 'a>>,
    pub tools: Vec<Piece<'a, M>>,
    /// Those that are but a round icon: after the others on the desktop, beside a phone's main button or, where the page has
    /// none, at the end of its title's line.
    pub aside: Vec<Piece<'a, M>>,
    pub body: Piece<'a, M>,
    pub drawer: Option<Drawer<'a, M>>,
    /// Menus and dialogs, over everything (they are given the whole window).
    pub overlay: Option<Piece<'a, M>>,
    /// How much of the interface around the body shows (less while a solve runs).
    pub chrome: f32,
    /// What a phone's page is of (a puzzle, an event), chosen from its menus: its name, what is chosen now, and what opens
    /// the choice.
    pub more: Option<(String, String, M)>,
    /// The body takes the whole window: no header, no navigation (a training module running).
    pub solo: bool,
    /// How deep the page is in its section: one deeper slides in from the right, one less deep from the left.
    pub depth: i32,
    /// Which page of its section it is where no tab says so (the timer's puzzle): one further comes in from the right.
    pub page: usize,
    /// What the page has to say, in a few words under its title.
    pub say: Option<String>,
    /// The colour the page stands on its ground.
    pub block: crate::block::Block,
}

impl<'a, M: 'a> View<'a, M> {
    pub fn new(title: String, body: impl FnOnce(&mut Ui, &mut Vec<M>) + 'a) -> Self { Self { title, lead: None, tabs: vec![], panes: vec![], faces: None, tools: vec![], aside: vec![], body: Box::new(body), drawer: None, overlay: None, chrome: 1.0, more: None, solo: false, depth: 0, page: 0, say: None, block: Default::default() } }

    pub fn map<N: 'a>(self, f: impl Fn(M) -> N + Clone + 'a) -> View<'a, N> {
        View {
            title: self.title,
            lead: self.lead.map(|p| map_piece(p, f.clone())),
            tabs: self.tabs.into_iter().map(|(n, m, on)| (n, f(m), on)).collect(),
            panes: self.panes.into_iter().map(|(n, m, on)| (n, f(m), on)).collect(),
            faces: self.faces,
            tools: self.tools.into_iter().map(|p| map_piece(p, f.clone())).collect(),
            aside: self.aside.into_iter().map(|p| map_piece(p, f.clone())).collect(),
            body: map_piece(self.body, f.clone()),
            drawer: self.drawer.map(|d| Drawer { wide: d.wide, open: d.open, key: d.key, title: d.title, sub: d.sub, back: d.back.map(&f), from: d.from, close: f(d.close), body: map_piece(d.body, f.clone()) }),
            overlay: self.overlay.map(|p| map_piece(p, f.clone())),
            chrome: self.chrome,
            more: self.more.map(|(n, v, m)| (n, v, f(m))),
            solo: self.solo,
            depth: self.depth,
            page: self.page,
            say: self.say,
            block: self.block,
        }
    }
}
