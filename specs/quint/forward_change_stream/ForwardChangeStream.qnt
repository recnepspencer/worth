// proof-mirror: crates/worth-relational-publication/src/publication/touch_window/mainline.rs:104-153 sha256:2b93885cb892dff788ad932f83f89a2fd949245643948636ce630681c43a3a8e
// Stream ranks are the selected tip's first-parent order. Publication slots
// on another branch have no rank here and cannot appear in a page.
module ForwardChangeStream {
  const PAGE: int
  const NEWEST_FIRST: bool

  var prior: int
  var cursor: int
  var tip: int
  var rows: List[int]

  action init = all {
    prior' = 0, cursor' = 0, tip' = 0, rows' = [],
  }

  action bind(after: int, through: int): bool = all {
    0 <= after and after <= through,
    prior' = after, cursor' = after, tip' = through, rows' = [],
  }

  action read = {
    val end = if (cursor + PAGE <= tip) cursor + PAGE else tip
    val start = if (NEWEST_FIRST and cursor + PAGE < tip) tip - PAGE else cursor
    all {
      prior' = cursor, cursor' = end, tip' = tip,
      rows' = range(1, PAGE + 1).foldl([], (out, i) => if (i <= end - cursor) out.append(start + i) else out),
    }
  }

  action step = any {
    read,
    {
      nondet through = oneOf(0.to(8))
      nondet after = oneOf(0.to(8))
      bind(after, through)
    },
  }

  val exactPage =
    prior <= cursor and cursor <= tip and
    cursor - prior <= PAGE and rows.length() == cursor - prior and
    0.to(PAGE - 1).forall(i => i >= rows.length() or rows[i] == prior + 1 + i)
}

module ForwardPages {
  import ForwardChangeStream(PAGE = 3, NEWEST_FIRST = false).*
}

module NewestPageMutant {
  import ForwardChangeStream(PAGE = 3, NEWEST_FIRST = true).*
}
