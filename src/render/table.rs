//! Tabulky.

use ego_tree::NodeRef;
use ratatui::style::{Color, Modifier, Style};
use scraper::Node;

use super::out::{Out, push_str};
use super::{Ctx, Frame, Line, Renderer, Span, UNBOUNDED, line_width};
use crate::page::{attr, tag};

/// Barva čar.
const DIM: Style = Style::new().fg(Color::DarkGray);

/// Buňka a místo, které v tabulce zabírá.
struct Cell<'a> {
    node: NodeRef<'a, Node>,
    col: usize,
    span: usize,
}

impl<'a> Renderer<'a> {
    /// Vykreslí buňku samostatně do dané šířky.
    fn cell(&mut self, node: NodeRef<'a, Node>, width: usize, ctx: Ctx) -> Out {
        let outer = std::mem::replace(&mut self.out, Out::new(width));
        let lists = std::mem::take(&mut self.lists);
        let bold = ctx.style.add_modifier(Modifier::BOLD);
        let style = if tag(node) == "th" { bold } else { ctx.style };
        if let Some(id) = attr(node, "id") {
            self.out.anchor(id);
        }
        self.children(node, Ctx { style, ..ctx });
        self.out.flush();
        self.lists = lists;
        std::mem::replace(&mut self.out, outer)
    }

    pub(super) fn table(&mut self, table: NodeRef<'a, Node>, ctx: Ctx) {
        self.out.margin();
        let mut row_nodes = Vec::new();
        for n in table.children() {
            match tag(n) {
                "tr" => row_nodes.push(n),
                "thead" | "tbody" | "tfoot" => row_nodes.extend(n.children().filter(|r| tag(*r) == "tr")),
                "caption" => self.walk(n, ctx),
                _ => {}
            }
        }
        let (rows, cols) = grid(&row_nodes);
        let nested = table.descendants().skip(1).any(|n| tag(n) == "table");
        let header = rows.first().is_some_and(|r| !r.is_empty() && r.iter().all(|c| tag(c.node) == "th"));
        let gap = if header { 3 } else { 2 };
        let gaps = gap * cols.saturating_sub(1);
        let framed = header && !nested && cols > 1 && self.can_frame() && self.out.avail() >= 4 + gaps + cols * 5;
        let room = self.out.avail().saturating_sub(gaps + if framed { 4 } else { 0 });

        // Tabulky použité k rozvržení stránky a příliš těsné tabulky vypíšeme pod sebe.
        if nested || cols < 2 || room < cols * 5 {
            self.stacked_table(&row_nodes, &rows, ctx);
            return self.out.margin();
        }

        let columns = Columns { widths: distribute(&self.natural_widths(&rows, cols, ctx), room), gap, ruled: header };
        let outer = framed.then(|| self.open_frame());
        let mut frame = Frame::default();
        for (y, (tr, row)) in row_nodes.iter().zip(&rows).enumerate() {
            if let Some(id) = attr(*tr, "id") {
                self.out.anchor(id);
            }
            self.table_row(row, &columns, ctx);
            if header && y == 0 && (!framed || rows.len() > 1) {
                frame.rule = Some(self.out.lines.len());
                self.out.push_line(vec![Span { text: columns.rule(), style: DIM, item: None }]);
            }
        }
        if let Some(outer) = outer {
            frame.top = columns.ticks(rows.first());
            frame.bottom = columns.ticks(rows.last());
            self.close_frame(outer, frame);
        }
        self.out.margin();
    }

    /// Vypíše buňky pod sebe jako běžný obsah.
    fn stacked_table(&mut self, row_nodes: &[NodeRef<'a, Node>], rows: &[Vec<Cell<'a>>], ctx: Ctx) {
        for (tr, row) in row_nodes.iter().zip(rows) {
            if let Some(id) = attr(*tr, "id") {
                self.out.anchor(id);
            }
            for c in row {
                let style = if tag(c.node) == "th" { ctx.style.add_modifier(Modifier::BOLD) } else { ctx.style };
                self.out.flush();
                self.children(c.node, Ctx { style, ..ctx });
                self.out.flush();
            }
        }
    }

    /// Šířky sloupců, při kterých by se žádná buňka nemusela zalomit.
    fn natural_widths(&mut self, rows: &[Vec<Cell<'a>>], cols: usize, ctx: Ctx) -> Vec<usize> {
        let mut natural = vec![0; cols];
        for c in rows.iter().flatten().filter(|c| c.span == 1) {
            let items = self.items.len();
            let measured = self.cell(c.node, UNBOUNDED, ctx);
            self.items.truncate(items);
            let w = measured.lines.iter().map(line_width).max().unwrap_or(0);
            natural[c.col] = natural[c.col].max(w);
        }
        natural
    }

    fn table_row(&mut self, row: &[Cell<'a>], columns: &Columns, ctx: Ctx) {
        let mut cells = Vec::new();
        for c in row {
            let width = columns.width(c);
            cells.push(Rendered { col: c.col, width, out: self.cell(c.node, width.max(1), ctx) });
        }
        // Kotvy, obrázky a text mají místo podle buňky, teď dostanou to na stránce.
        let base = self.out.lines.len() + (self.out.blank.is_some() && !self.out.lines.is_empty()) as usize;
        for cell in &mut cells {
            self.out.adopt(&mut cell.out, base, self.out.indent() + columns.start(cell.col));
        }
        let height = cells.iter().map(|c| c.out.lines.len()).max().unwrap_or(0);
        for i in 0..height {
            self.out.push_line(columns.join(&cells, i));
        }
    }
}

/// Buňka vykreslená do šířky svých sloupců.
struct Rendered {
    col: usize,
    width: usize,
    out: Out,
}

struct Columns {
    widths: Vec<usize>,
    /// Mezera mezi sloupci.
    gap: usize,
    /// Oddělit sloupce svislou čarou.
    ruled: bool,
}

impl Columns {
    /// Kde na řádku sloupec začíná.
    fn start(&self, col: usize) -> usize {
        self.widths[..col].iter().sum::<usize>() + self.gap * col
    }

    fn width(&self, cell: &Cell) -> usize {
        self.widths[cell.col..cell.col + cell.span].iter().sum::<usize>() + self.gap * (cell.span - 1)
    }

    /// Složí `i`-té řádky buněk vedle sebe.
    fn join(&self, cells: &[Rendered], i: usize) -> Line {
        let mut line = Line::new();
        let mut x = 0;
        for cell in cells {
            let start = self.start(cell.col);
            let padding = start.saturating_sub(x);
            if self.ruled && cell.col > 0 && padding >= self.gap {
                push_str(&mut line, &" ".repeat(padding - 2), Style::default(), None);
                push_str(&mut line, "│ ", DIM, None);
            } else {
                push_str(&mut line, &" ".repeat(padding), Style::default(), None);
            }
            x = x.max(start);
            if let Some(content) = cell.out.lines.get(i) {
                x += line_width(content).min(cell.width);
                line.extend(content.iter().cloned());
            }
        }
        line
    }

    /// Čára pod záhlavím.
    fn rule(&self) -> String {
        self.widths.iter().map(|w| "─".repeat(*w)).collect::<Vec<_>>().join("─┼─")
    }

    /// Kde se svislé čáry na řádku dotýkají rámečku.
    fn ticks(&self, row: Option<&Vec<Cell>>) -> Vec<usize> {
        row.into_iter().flatten().filter(|c| c.col > 0).map(|c| self.start(c.col) - 2).collect()
    }
}

/// Rozmístí buňky do sloupců s ohledem na colspan a rowspan.
fn grid<'a>(rows: &[NodeRef<'a, Node>]) -> (Vec<Vec<Cell<'a>>>, usize) {
    let mut occupied: Vec<usize> = Vec::new();
    let mut cols = 0;
    let mut out = Vec::new();
    for tr in rows {
        let mut col = 0;
        let mut row = Vec::new();
        let mut next = vec![0; occupied.len()];
        for (i, left) in occupied.iter().enumerate() {
            next[i] = left.saturating_sub(1);
        }
        for node in tr.children().filter(|n| matches!(tag(*n), "td" | "th")) {
            let number = |name, max| attr(node, name).and_then(|s| s.trim().parse().ok()).unwrap_or(1usize).clamp(1, max);
            let (span, down) = (number("colspan", 50), number("rowspan", 1000));
            while occupied.get(col).is_some_and(|left| *left > 0) {
                col += 1;
            }
            if next.len() < col + span {
                next.resize(col + span, 0);
            }
            next[col..col + span].iter_mut().for_each(|n| *n = (*n).max(down - 1));
            row.push(Cell { node, col, span });
            col += span;
            cols = cols.max(col);
        }
        occupied = next;
        out.push(row);
    }
    (out, cols)
}

/// Úzké sloupce dostanou, co potřebují, zbytek se rozdělí mezi široké.
fn distribute(natural: &[usize], room: usize) -> Vec<usize> {
    let mut order: Vec<usize> = (0..natural.len()).collect();
    order.sort_by_key(|&i| natural[i]);
    let mut widths = vec![0; natural.len()];
    let mut left = room;
    for (done, &i) in order.iter().enumerate() {
        widths[i] = natural[i].min(left / (natural.len() - done));
        left -= widths[i];
    }
    widths
}
