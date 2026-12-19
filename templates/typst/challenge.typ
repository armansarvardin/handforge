// handforge challenge template for PDF documents (design D7).
//
// The Markdown-to-Typst converter in crates/handforge-content/src/render/typst.rs copies this
// file to the top of every generated document, applies `challenge` with the challenge metadata,
// and starts each document (brief, guide) with `hf-part`, which begins a new page.
//
// It only names fonts bundled with the Typst CLI (system fonts fill in missing glyphs), loads
// nothing from the network, and sets no document date, so builds are reproducible.

#let hf-ink = rgb("#1f2328")
#let hf-muted = rgb("#59636e")
#let hf-rule = rgb("#d1d9e0")
#let hf-subtle = rgb("#f6f8fa")
#let hf-accent = rgb("#0969da")

#let hf-callout-styles = (
  note: (label: "Note", color: rgb("#0969da")),
  tip: (label: "Tip", color: rgb("#1a7f37")),
  important: (label: "Important", color: rgb("#8250df")),
  warning: (label: "Warning", color: rgb("#9a6700")),
  caution: (label: "Caution", color: rgb("#cf222e")),
)

// A GitHub-style alert. `kind` is a key of `hf-callout-styles`.
#let hf-callout(kind, body) = {
  let style = hf-callout-styles.at(kind, default: hf-callout-styles.note)
  block(
    width: 100%,
    breakable: true,
    inset: (left: 12pt, right: 10pt, y: 8pt),
    radius: (right: 3pt),
    fill: style.color.lighten(93%),
    stroke: (left: 3pt + style.color),
    {
      block(below: 0.7em, text(weight: "bold", fill: style.color, style.label))
      body
    },
  )
}

// The box in front of a task list item.
#let hf-checkbox(done) = box(
  width: 0.72em,
  height: 0.72em,
  baseline: 0.06em,
  radius: 1.5pt,
  stroke: 0.6pt + (if done { hf-accent } else { hf-muted }),
  fill: if done { hf-accent } else { none },
)

// A task list item: the checkbox, then the item's content aligned after it. `done: none` is a
// plain item in a task list and gets a bullet.
#let hf-task(done, body) = grid(
  columns: (0.72em, 1fr),
  column-gutter: 0.45em,
  align: (center + top, left + top),
  box(height: 0.8em, align(bottom, if done == none [•] else { hf-checkbox(done) })),
  body,
)

// An image scaled down to fit the text width and a maximum height, never scaled up.
#let hf-image(path, alt: none) = layout(bounds => {
  let natural = measure(image(path))
  let max-height = 15cm
  if natural.width == 0pt or natural.height == 0pt {
    image(path, width: 100%, alt: alt)
  } else {
    let scale = calc.min(1.0, bounds.width / natural.width, max-height / natural.height)
    image(path, width: natural.width * scale, alt: alt)
  }
})

// Shown in place of an image file that does not exist.
#let hf-missing(path) = block(
  width: 100%,
  inset: 8pt,
  radius: 3pt,
  stroke: (paint: rgb("#cf222e"), thickness: 0.6pt, dash: "dashed"),
  text(fill: rgb("#cf222e"))[Missing image: #raw(path)],
)

// Starts a document (such as the brief or the guide) on a new page and names it in the header.
#let hf-part(name) = {
  pagebreak(weak: true)
  [#metadata(name) <hf-part>]
}

#let hf-difficulty(level) = {
  for i in range(5) {
    box(
      baseline: -0.05em,
      circle(
        radius: 3.2pt,
        stroke: 0.7pt + hf-accent,
        fill: if i < level { hf-accent } else { none },
      ),
    )
    h(2.5pt)
  }
}

#let hf-hours(core, stretch) = {
  let parts = ()
  if core != none {
    parts.push([#core h core])
  }
  if stretch != none and stretch > 0 {
    parts.push([#stretch h stretch])
  }
  parts.join(" + ")
}

#let hf-cover(
  title: "",
  week: none,
  difficulty: none,
  hours-core: none,
  hours-stretch: none,
  topics: (),
  real-world-system: none,
) = page(header: none, footer: none, {
  let field(body) = text(size: 8.5pt, weight: "bold", fill: hf-muted, tracking: 0.08em, upper(body))
  let rows = ()
  if difficulty != none {
    rows += (field[Difficulty], [#hf-difficulty(difficulty) #h(3pt) #difficulty / 5])
  }
  if hours-core != none or hours-stretch != none {
    rows += (field[Estimated time], hf-hours(hours-core, hours-stretch))
  }
  if real-world-system != none {
    rows += (field[Real-world system], real-world-system)
  }
  if topics.len() > 0 {
    let pills = topics.map(t => box(
      inset: (x: 4pt, y: 2pt),
      outset: (y: 1pt),
      radius: 2pt,
      fill: hf-subtle,
      stroke: 0.5pt + hf-rule,
      raw(t),
    ))
    rows += (field[Topics], pills.join([ ]))
  }

  v(16%)
  text(
    size: 10pt,
    weight: "bold",
    fill: hf-accent,
    tracking: 0.12em,
    upper(if week != none [Week #week] else [handforge challenge]),
  )
  v(0.4em)
  block(text(size: 28pt, weight: "bold", fill: hf-ink, title))
  v(0.8em)
  line(length: 28%, stroke: 2pt + hf-accent)
  v(1.6em)
  if rows.len() > 0 {
    grid(
      columns: (auto, 1fr),
      column-gutter: 1.4em,
      row-gutter: 1em,
      align: (left + horizon, left + horizon),
      ..rows,
    )
  }
  v(1fr)
  text(size: 8.5pt, fill: hf-muted)[handforge · one hand-written systems challenge per week]
})

// The document show rule: `#show: challenge.with(title: "…", week: 3, …)`.
#let challenge(
  title: "",
  week: none,
  difficulty: none,
  hours-core: none,
  hours-stretch: none,
  topics: (),
  real-world-system: none,
  body,
) = {
  set document(title: title, date: none)
  set text(size: 10.5pt, fill: hf-ink, lang: "en")
  set par(justify: true, leading: 0.62em)
  set page(
    paper: "a4",
    margin: (x: 2.3cm, top: 2.7cm, bottom: 2.4cm),
    header: context {
      let page = here().page()
      if page > 1 {
        let parts = query(<hf-part>).filter(m => m.location().page() <= page)
        let left = if week != none [Week #week · #title] else [#title]
        let right = if parts.len() > 0 { parts.last().value } else { [] }
        set text(size: 8.5pt, fill: hf-muted)
        set par(justify: false)
        block(
          width: 100%,
          inset: (bottom: 4pt),
          stroke: (bottom: 0.4pt + hf-rule),
          grid(columns: (1fr, auto), column-gutter: 1em, left, right),
        )
      }
    },
    footer: context {
      if here().page() > 1 {
        set text(size: 8.5pt, fill: hf-muted)
        align(center, counter(page).display())
      }
    },
  )

  set heading(numbering: none)
  show heading: set block(above: 1.5em, below: 0.75em)
  show heading.where(level: 1): set text(size: 20pt, weight: "bold")
  show heading.where(level: 2): set text(size: 15pt, weight: "bold")
  show heading.where(level: 3): set text(size: 12pt, weight: "bold")
  show heading.where(level: 4): set text(size: 10.5pt, weight: "bold", style: "italic")

  show link: set text(fill: hf-accent)
  show raw.where(block: false): box.with(
    fill: hf-subtle,
    inset: (x: 2.5pt, y: 0pt),
    outset: (y: 2.5pt),
    radius: 2pt,
  )
  show raw.where(block: true): it => block(
    width: 100%,
    breakable: true,
    inset: 8pt,
    radius: 3pt,
    fill: hf-subtle,
    stroke: 0.5pt + hf-rule,
    {
      set par(justify: false)
      set align(left)
      set text(size: 8.5pt)
      it
    },
  )

  set table(
    stroke: 0.5pt + hf-rule,
    inset: (x: 6pt, y: 5pt),
    fill: (_, y) => if y == 0 { hf-subtle },
  )
  show table.cell.where(y: 0): set text(weight: "bold")
  show table: set par(justify: false)

  set figure(gap: 0.8em)
  show figure.caption: set text(size: 9pt, fill: hf-muted)
  show figure: set block(breakable: true)

  show quote.where(block: true): it => block(
    inset: (left: 10pt, y: 2pt),
    stroke: (left: 2pt + hf-rule),
    text(fill: hf-muted, it.body),
  )

  hf-cover(
    title: title,
    week: week,
    difficulty: difficulty,
    hours-core: hours-core,
    hours-stretch: hours-stretch,
    topics: topics,
    real-world-system: real-world-system,
  )
  counter(page).update(1)
  body
}
