# henia query

`henia query '<pattern>...'` matches a pattern against every library skill and
its resources, and prints one row per match, with one line per capture.
Patterns are S-expressions over the document tree, in the query language of
[satz](https://github.com/srnnkls/satz): a `?variable` constrains or joins,
and a capture, as in `(code) @c`, names what a row prints. `henia q` is the same command.

The examples on this page run over a project with two skills, a resource and
a [component](components.md):

````bash
git init -q notes && cd notes
mkdir -p .henia/skills/release/reference .henia/skills/changelog .henia/components
cat > .henia/components/step.md <<'EOF'
---
form: container
attributes:
  order:
    type: number
  tags:
    type: list
render: keep
---
EOF
cat > .henia/skills/release/SKILL.md <<'EOF'
---
name: release
description: Cut a release. Use when tagging a version.
---

# Release

Draft the notes with :$changelog, then work through the
[checklist](reference/checklist.md).

## Tag

```bash
git tag -s "v$VERSION" -m "v$VERSION"
git push origin "v$VERSION"
```

:::step{order=1 tags="git signing"}
Sign the tag.
:::

## Publish

Run `make publish` once the tag is pushed.
EOF
cat > .henia/skills/release/reference/checklist.md <<'EOF'
# Checklist

1. CI is green on `main`.
2. The changelog entry is merged.
EOF
cat > .henia/skills/changelog/SKILL.md <<'EOF'
---
name: changelog
description: Draft release notes from the commits since the last tag.
---

# Changelog

Group the commits since the last tag by type. Tag as :$release#tag says,
then sign as :$release#signing says.

## Format

```bash
git log --oneline "$(git describe --tags --abbrev=0)..HEAD"
```
EOF
````

A capture prints the address `henia show` reads, the lines it spans, its type
and its first line:

```console
$ henia query '(skill :id "release" (heading) @h)' --limit 2
@h  release#release  L1  heading  Release
@h  release#tag  L6  heading  Tag
henia query: 2 of 4 rows shown
```

Here is how many code blocks each language has, most first:

```console
$ henia query '(code :lang ?l @lang) @c (group @lang (count @c @n))' --sort '-@n'
@lang  bash
@c  2 nodes
@n  2
```

## Examples

```
henia query '(skill :id "gestalt" (heading) @h)'
henia query '(skill :id "gestalt" (paragraph)? @prev . (paragraph :contains "cozo") @hit . (paragraph)? @next)'
henia query '(section :id "tag" (code :lang "bash") @c)'
henia query '(skill (link :target "release")) @s' --canonical
henia query '(skill :id "changelog" (reaches (skill) @t))' --canonical
henia query '(skill (not (inbound (skill)))) @orphan' --canonical
henia query '(link :anchor /./ (not (to (section)))) @broken' --canonical
henia query '(reference :kind "skill" :name ?n @n) @r (not (skill :id ?n))' --canonical
henia query '(directive :name "step" :order 1 :tags "signing") @d' --canonical
henia query '(skill :id ?x (paragraph :text ?t) @a) (skill :id (after ?x) (paragraph :text (near ?t 0.6)) @b)'
henia query '(file :path /\.md$/ (paragraph :words 10..) @p)'
henia query '(skill :id "release" > (file :main true (heading :level 1..2) @h))'
henia query '(section > (heading) @title (code :lang "bash") @c)'
henia query '[(code :lang "toml") (code :lang "yaml")] @c'
henia query '(code :inline true :matches /^make (?<target>[a-z]+)$/) @c (section :id ?target) @s'
henia query '(code :lang ?l) @c (group ?l)'
henia query '(skill (code :lang "bash")? @c) @s (group @s (count @c @n))'
henia query '(skill :id ?s) @t (skill :id (not ?s) (link :target ?s) @l)? (group @t (count @l @n))' --canonical
henia query '(skill (code)? @c) @s (group @s (count @c @n (>= 1)) (sum :lines @c @l))' --sort '-@n'
henia query '(code :lang "bash" @l :words ?w @w) @c' --sort '-@w'
henia query '(define (shell @c) (code :lang "bash") @c) (section :level 2 (shell @c)) @s'
henia query '(section :level ?a > (section :level (> (+ ?a 1))) @skip)'
```

## Types

| Type | Keys |
|---|---|
| `skill` | `:id` (name, or `package:name`), `:name`, `:package`, `:ref` (the address `henia show` reads), `:dir` |
| `file` | `:path` (relative to the skill), `:main` (`true` for SKILL.md), `:kind`, `:file` (the path on disk) |
| `section` | `:id` (heading anchor, as in `henia show skill#id`, numbered when repeated: `usage`, `usage-1`), `:title`, `:level` |
| `heading` | `:level` |
| `paragraph`, `item`, `quote`, `table` | |
| `list` | `:ordered` |
| `code` | `:lang`; `:inline` (`true` for a code span, `false` for a block) and, on a span, `:ticks`, its backtick count |
| `row` | in a `table`: `:index` (`0` for the header) and `:header`; in lint data: `:table`, `:key` or `:index`, and `:value` |
| `cell` | `:index` and `:column`, the text of its column's header cell |
| `link`, `image` | `:url`, `:dest`; for links into a skill also `:target` (skill name), `:path` (file in it) and `:anchor` (section id); see [Links and references](#links-and-references) |
| `reference` | `:kind` (`skill`, `command`, `agent`, `tool` or `file`), `:name`, `:anchor` and `:label` |
| `directive` | `:name` and its attributes, typed by the component that declares it |
| `frontmatter` | its scalar keys |
| `entry` | in `frontmatter`, one per scalar: `:key` (dotted for nested maps), `:value`, `:index` for a list item, and `:tag`, the YAML type, as in `!!str` |
| `problem` | `:kind` (`frontmatter` or `markup`) and `:message` |
| `_` | any type, any key |

A section holds its heading and everything up to the next heading of the same
or a higher level. A table holds a row per line, the header first, and a row
holds a cell per column. A row's text is its line from pipe to pipe, and a
cell's text its trimmed content. The rows of lint `data` are `row` nodes too,
outside any table and with a `:table` key: `:table` selects them, while
`(table (row ...))`, `:header` or a nested `(cell ...)` selects table rows.
Directives follow the generic directive syntax: `:name[label]{attrs}` inline,
`::name{attrs}` as a leaf and `:::name{attrs}` around a block.

Markup that does not parse becomes a `problem` node under its file, such as an
unclosed directive or a repeated attribute. Files other than Markdown hold
paragraphs separated by blank lines.

Every type also takes these keys:

- `:text "exact"`, `:contains "case-insensitive"` and `:matches /regexp/`;
- `:words` and `:chars`, word and character counts, and `:lines`, the line
  count;
- `:norm`, the text lower-cased with whitespace collapsed;
- `:node`, an id in document order;
- `:position`, the file path, then the offset;
- `:dynamic`, `true` on source text that holds a template expression.

On a `file`, `:words`, `:chars` and `:lines` count the text the query reads,
frontmatter excluded. On a `skill` they sum over its files. `:text` stays empty
on both.

### Links and references

A reference such as `:$changelog`, `:skill[changelog]` or `:@reviewer` is a
`reference` node, whatever form it is written in; a backticked sigil the
cutover release still reads is one too. Below each skill reference sits a
`link` with `:ref "skill"` and `:target`, plus `:path "SKILL.md"` and
`:anchor` when the reference names a section, so the relations below follow
references as they follow Markdown links:

```console
$ henia query '(reference :name ?n @n :anchor ?a @a) @r' --canonical
@n  release
@a  tag
@r  changelog#changelog  L8  reference

@n  release
@a  signing
@r  changelog#changelog  L9  reference
```

A relative link into a skill takes `:target`, `:path` and `:anchor` from its
destination. A rendered `:slot` links to each skill selected to provide it,
with `:ref "slot"` and `:slot`.

## Values

- `:level`, `:words`, `:chars` and `:lines` take a number or a range: `1..3`,
  `80..` or `..20`. A number may be decimal: `:level 2.0` is `:level 2`.
- Any numeric value takes `(> n)`, `(>= n)`, `(< n)` or `(<= n)`; a
  `YYYY-MM-DD` date takes `(older days)`, counted from now.
- A comparison also takes a `?variable` or arithmetic over variables, numbers
  and lint params: `(+ a b …)`, `(- a b …)`, `(- a)`, `(* a b …)` and
  `(/ a b …)`; dividing by 0 matches nothing. Arithmetic alone compares
  equal: `:level (+ ?l 1)` is one level below `?l`, and `:words (> (* ?w 2))`
  more than twice `?w`. Values that are not numbers fail the comparison.
- Other values compare exactly. Quote them with `"`, or leave single words
  bare.
- A `/regexp/` matches any key, as in `:url /^https:/` or `:title /^Phase/`.
  `#"regexp"` is the same regexp quoted instead, so it holds `/` as is:
  `:url #"^https://example\.com/"`. Inside it, `\"` is a quote and every
  other backslash belongs to the regexp. See
  [Regular expressions](#regular-expressions).
- A named group binds the variable of its name:
  `:matches /^make (?<target>[a-z]+)$/` binds `?target`. `:text` compares
  trimmed text, `:matches` the text as written.
- A directive attribute declared in its package's components compares by its
  declared type. A `boolean` compares by truth value, and a bare key is
  `true`: `:::routes{ordered}` and `{ordered=1}` match `:ordered true`, while
  `:::routes` matches neither `true` nor `false`. A `number` compares by
  value: `{order=1.0}` matches `:order 1` and `:order (> 0)`. A `list`
  matches when any of its space-separated elements equals the value or
  matches the `/regexp/`: `{tags="git signing"}` matches `:tags "signing"`.
  An undeclared directive or attribute, or a value its declaration rejects,
  compares as the authored string. A `?variable` binds the authored string.
- `(not value)` negates, as in `:lang (not "sh")` or `:id (not ?x)`.
- A `?variable` binds the key's value. Every other use of it must be equal,
  which joins the patterns that share it.
- In lint modules, numbers and thresholds may be params, written with a
  leading `$`, as in `(> $max-lines)`. `henia query` supplies none.

Compared with a variable:

- `(after ?x)` and `(before ?x)` sort after or before it. `:id (after ?x)`
  lists each pair once, and `:node (after ?n)` never pairs a node with
  itself.
- `(contains ?x)` holds it as a substring, ignoring case.
- `(covers ?x)` is it or a dotted prefix of it: `code.style` covers
  `code.style.go`.
- `(within ?x)` is it or a dotted extension of it: `code.style.go` lies within
  `code.style`.
- `(near ?t 0.6)` shares at least that Jaccard share of three-word shingles.
- `(overlap ?t 0.9)` shares at least that share of the shorter text's
  shingles.
- `(similar ?t 0.85)` has at least that cosine similarity under a local
  Model2Vec model: `--model DIR` or `--model ORG/NAME` (a Hugging Face repo id
  resolved in the local cache at `main`), else `[lint.semantic] model` or
  `model_path`.

`near` and `overlap` intersect the shingle sets exactly. A threshold of 0 or
below turns the comparison off: nothing matches it. Model2Vec embeddings lose
word order, so a negated sentence can score higher than a paraphrase, and
thresholds do not carry over between models or from the lexical measures. See
[Paragraph similarity](paragraph-similarity.md).

## Captures

A capture applies to what immediately precedes it, as in tree-sitter:

- After a pattern, it captures the node: `(code) @c`, `(link)? @l`.
- After a `?variable`, it captures the variable's value and prints it as a
  column: `(skill :id ?s @s (code) @c)`. The capture counts as a use of the
  variable. `?` and `@` names never collide, so `?s @s` is fine, and
  `:lang ?l @lang` names the column.
- After any other value, it captures the node's value for that key:
  `:lang "bash" @l`, `:url /^https:/ @u`, `:words (> 10) @w`.
- After a similarity threshold or an aggregate, it captures the result:
  `(near ?t 0.6 @score)`, `(count @c @n)`.

A capture cannot follow nothing: `(skill @s (code))` is an error. A value
capture takes a name of its own and holds one value per match, so it cannot
sit under `*` or `+` or inside `(not ...)`.

## Grammar

```
query    := form* (pattern | "(" "not" pattern ")")+ (group | edit+)?  ; patterns join on shared variables
edit     := "(" ("replace" | "insert-before" | "insert-after") @capture "template" ")"
          | "(" "delete" @capture ")"
form     := "(" "define" "(" name (?variable | @capture)* ")" pattern+ ")"
          | "(" "import" module ")"
pattern  := "(" type item* ")" quant? capture?  ; captures the node
          | "[" pattern+ "]" quant? capture?  ; alternatives
value    := "string" | word | number | range | /regexp/ | #"regexp" | ?variable
          | $param | "(" "not" value ")" | "(" comparison expr ")" | arith
          | "(" ("after" | "before" | "contains" | "covers" | "within") ?variable ")"
          | "(" ("near" | "overlap" | "similar") ?variable threshold capture? ")"
comparison := ">" | ">=" | "<" | "<=" | "older"  ; older takes a number or $param
expr     := number | $param | ?variable | arith
arith    := "(" ("+" | "-" | "*" | "/") expr+ ")"
item     := :key value capture? | pattern | ">" pattern | "."  ; captures the value
          | "(" "not" (pattern | relation) ")" | relation
relation := "(" ("reaches" | "inbound" | "to" | "from") pattern ")"
quant    := "?" | "*" | "+"  ; only "?" on a top-level pattern
capture  := "@" name
group    := "(" "group" key* aggregate* ")"
key      := ?variable | @capture
aggregate := "(" "count" (@capture | ?variable) capture? filter? ")"
          | "(" "sum" measure @capture capture? filter? ")"
          | "(" ("min" | "max") (measure @capture | :level @capture | ?variable | @value) capture? filter? ")"
measure  := ":words" | ":lines" | ":chars"
filter   := "(" (">" | ">=" | "<" | "<=") (number | $param) ")"
comment  := ";" to the end of the line
```

The grammar is satz's. Henia reads edit forms but applies none: a query that
ends in edits prints its rows.

## Structure

- A nested pattern matches a descendant at any depth; `>` requires a direct
  child. A section's own heading is `> (heading)`, while `(heading)` also
  reaches the headings of its subsections.
- `.` between two nested patterns makes them adjacent siblings. Before the
  first or after the last, it pins the first or last child. Unanchored nested
  patterns match in document order.
- `?`, `*` and `+` make a sibling optional or repeated. An optional sibling or
  relation target falls back per enclosing row: when no candidate unifies with
  it, the row stays once with its captures empty.
- `[P1 P2]` matches either. Every alternative binds the same variables.
- `(not P)` rejects a node with a descendant matching P, or with a related
  node for `(not (to P))` and the like.
- `(reaches P)` inside a `skill` matches the skills its links and references
  reach, transitively, slots included. `(inbound P)` matches the skills whose
  links reach it.
- `(to P)` inside a `link` matches what the link names: the section of an
  `:anchor`, else the file of a `:path`, else the skill. A dangling link
  matches nothing. `(from P)` matches the links that name the node.

```console
$ henia query '(skill :id "changelog" (reaches (skill) @t))' --canonical
@t  changelog  skill
@t  release  skill
$ henia query '(link :anchor /./ (not (to (section)))) @broken' --canonical
@broken  changelog#changelog  L9  link
```

`release` has no section `signing`, so that reference dangles.

## Joins

Patterns side by side match together, joined on the variables they share, and
print their captures.

- A top-level `P?` is a left join. The required patterns join first; then each
  row joins every match of `P`, or stays once with `P`'s captures empty. A
  query needs at least one required pattern.
- A top-level `(not P)` drops the rows for which P matches with the same
  variables. It must share a variable bound by a required pattern. Inside
  `(not P)`, a variable bound outside joins; one bound only inside stays
  local.
- A top-level `(not P)` connects the patterns whose variables it mentions
  outside an optional pattern or a nested `(not ...)`. They pair up, and the
  negation keeps the pairs P misses:
  `(skill :id ?a) @a (skill :id ?b) @b (not (skill :id ?a (link :target ?b)))`
  pairs each skill with every skill it does not link to.
- A variable bound in an optional pattern may recur only after a required
  binder has matched, and there the optional mention compares. The required
  binder is one of these:
  - an attribute of the pattern that holds the optional one;
  - a required sibling written before it;
  - for a relation target, any required sibling or earlier relation;
  - for a top-level `P?`, any required pattern.

## Defines

A query may start with `(define (name ?var @capture ...) pattern...)` forms
that name patterns for it to call, as lint modules do. A call passes the
variables and captures it binds; every other variable stays local to each
call.

```console
$ henia query '(define (shell @c) (code :lang "bash") @c) (section :level 2 (shell @c)) @s'
@c  changelog#format  L8-10  code  git log --oneline "$(git describe --tags --abbrev=0)..HEAD"
@s  changelog#format  L6-10  section  Format

@c  release#tag  L8-11  code  git tag -s "v$VERSION" -m "v$VERSION"
@s  release#tag  L6-15  section  Tag
```

A define that calls itself, directly or through other defines, or that is
defined more than once, is recursive. Each definition is a clause, and a call
matches what any clause derives: the clauses run over the tree and over what
they derived so far until nothing new follows. A recursive define takes
`?variables` only, and is called at the top level of a query or a clause,
joined to its patterns on shared variables, without a capture. It may be
negated at the top level of a query, but not inside its own clauses or those
of the defines it calls.

`(import module)` brings in a module's defines in [lint modules](lint-rules.md#modules);
`henia query` reads no modules, so it rejects an import.

## Grouping

`(group ...)` ends a query. It turns the rows into one row per distinct
combination of keys:

```console
$ henia query '(skill :id ?s) @t (skill :id (not ?s) (link :target ?s) @l)? (group @t (count @l @n))' --sort '-@n' --canonical
@t  release  skill
@l  2 nodes
@n  2

@t  changelog  skill
@l  1 node
@n  1
```

- A `?variable` key groups by its value, as does a value capture. A node
  capture key groups by its nodes, so one node per `(skill) @s` gives one row
  per skill. Rows where the key is unbound or empty form one group.
- Without keys, the whole result is one group, even when nothing matches.
  With keys, no match means no rows. Without aggregates, the rows are the
  distinct keys.
- `(count @c)` counts the distinct nodes of a capture in the group, and
  `(count ?x)` or `(count @x)` the distinct values of a variable or value
  capture. Empty captures count 0, so `(skill (code)? @c) @s` reports skills
  without code as 0.
- `sum`, `min` and `max` read `:words`, `:lines` or `:chars` from the distinct
  nodes of a capture; `min` and `max` also read `:level`, or the numeric
  values of a `?variable` or value capture. With no operand, the result is
  unbound.
- A filter such as `(>= 3)` or `(< $min-inbound)` drops the groups that fail
  it, and those whose result is unbound.
- A capture after the aggregate names its result, as in `(count @c @n)`.
  Variables other than the keys are dropped; every capture stays, a value
  capture with the distinct values of its group.

## Rejected queries

The reader rejects a query with a message, the query line, a caret under the
offending token and, where it knows one, a suggested fix, then two examples:

```console
$ henia query '(heading :text ?t) @h'
henia query: ?t appears only once, so it matches anything
  (heading :text ?t) @h
                 ^
  use ?t again to join on it, or drop it
examples:
  henia query '(skill :id "gestalt" (heading) @h)'
  henia query '(skill :id "gestalt" (paragraph)? @prev . (paragraph :contains "cozo") @hit . (paragraph)? @next)'
henia query --grammar prints the language
```

It rejects:

- a variable that appears once, since it would match anything;
- a variable that is compared but never bound, or bound only in an optional
  pattern and used again without an earlier required binder;
- top-level patterns that share no variable, directly or through a top-level
  `(not P)`, since every combination would match, and a top-level `(not P)`
  that shares none, since it would drop every row or none;
- alternatives that bind different variables, and captures inside
  `(not ...)`;
- a capture that follows no pattern or value, and two captures of one name
  where either is a value;
- `*` or `+` on a top-level pattern, a group key captured under `*` or `+`,
  and a value capture under `*` or `+`;
- a variable after an aggregate or a similarity threshold, which takes a
  capture, as in `(count @c @n)`;
- `(group ...)` inside a pattern, `sum` over a variable, and an aggregate
  `:key` other than those above;
- a range on a key other than `:level`, `:words`, `:lines` and `:chars`;
- an unknown type, or a key its type does not take;
- an `(import ...)`;
- a `--sort` name that no pattern binds or that `(group ...)` drops.

## Regular expressions

`:matches`, `/regexp/` and `#"regexp"` values compile with the Rust
[`regex`](https://docs.rs/regex) crate. Its syntax is RE2's, the syntax of
Go's `regexp`, with these differences:

- `\d`, `\w`, `\s` and `\b` are Unicode-aware: `\d` matches `٣` and `\w`
  matches `é`. Write `[0-9]` or `(?-u:\w)` for RE2's ASCII classes.
- Inside a class, `&&`, `--` and `~~` are intersection, difference and
  symmetric difference: `[a-z&&[^aeiou]]` is a consonant, where RE2 reads the
  class literally.
- `\<` and `\>` are start- and end-of-word boundaries; RE2 rejects them.
- `\Q…\E` quoting and `\C` are rejected; RE2 accepts them.

Named groups take either form, `(?<name>…)` or `(?P<name>…)`.

## Output

Each capture prints `@name  address  lines  type  first line`. The address
reads the enclosing section with `henia show`, as in
`skill/path#section  L12-14`: the skill, the path of a file other than its
`SKILL.md`, and the enclosing section's id after `#`. A skill or file prints no
lines, and a first line longer than 80 characters is cut with `…`.

- `--text` prints each node's whole text after its line.
- `--json` prints rows keyed by capture; a node is an object of `address`,
  `type`, `attrs`, `lines` and `text`, and a value capture a string, or a
  number for scores and aggregates.
- `--count` prints the number of rows.
- `--limit N` keeps the first N rows and says how many it left out.

`--count` wins over `--json`, and `--json` over `--text`.

A value capture prints as `@name  value`. A grouped row prints its variable
keys on one line, as `?l=bash`, then its captures: each node of a key capture
as above, every other node capture as `@c  N nodes` (or `N matches` for an
unnamed pattern), and each value capture and aggregate as `@n  41`. `--text`
prints every node of every capture. `--json` adds each variable of a row under
a `"?name"` key. `--count` counts the groups.

`--sort KEY` orders the rows by a `?var`, a value capture or a key of a node
capture, descending with a leading `-`: `--sort '-@n'`, `--sort '?l'` or
`--sort '-@h.level'`. Quote it, since shells expand `?`.

- A capture holding several nodes sorts by its first.
- Rows without a value sort last.
- Values compare as numbers when all of them are numbers, else as strings.
  Equal rows keep their order.
- Ungrouped rows print the sorted variable on their variable line.
- `--sort`, `--limit` and `--count` apply after grouping.

Rows print until the output budget runs out; a listing cut short says how many
of the rows it printed and suggests `--limit` or `--count`.

## Exit status

A query exits 0 whether or not it matches; one that matches nothing prints
`henia query: no matches`, under `--json` too. A `(similar …)` comparison
without a model prints `henia query: (similar …) needs a semantic model` and
exits 0 as well. A query the reader rejects, a missing or unreadable path, a
semantic model that does not load, or `--path` beside a library flag exits 2.
Messages print as `henia query: <message>` on stdout.

## Rendering

Skills are read as rendered for the caller, as `henia show` prints them:
templates are resolved, references take the harness's syntax, and lines count
from the top of the rendered text. `--harness` picks another harness.
`--canonical` reads skills as authored, with lines as in the files on disk;
there, a template block that opens a code fence or heading in one branch
leaves the Markdown after it unstructured. Resources are never rendered.

`--project DIR` reads another project's library, and `--package DIR` adds a
package for one query, as for the other runtime commands; see
[Skill runtime](runtime.md).

## Paths

`--path DIR` or `--path FILE` queries a Markdown tree in place of the library,
with the same patterns and output. It repeats, like `--package`:

```console
$ henia query '(heading :level 1) @h' --path .henia/skills --limit 2
@h  changelog#changelog  L6  heading  Changelog
@h  release#release  L6  heading  Release
henia query: 2 of 3 rows shown
```

- A directory yields every `.md` file below it. Below it, dot entries,
  Git-ignored paths, `.git`, `node_modules` and `vendor` are skipped.
- A file is read whatever its extension or location. A named file over 1 MiB,
  not valid UTF-8 or containing NUL is omitted with a
  `henia query: <path>: omitted: …` line, and the query runs over the rest.
- A file's path is its `--path` argument, cleaned, joined with the path below
  it. A capture outside any skill prints that path as its address.
- A directory holding `SKILL.md` is a `skill` owning the Markdown below it as
  its resources, with the directory name as its id; a skill at the root of a
  `--path` takes the name of the root directory, so `--path .` names it after
  the working directory. Skills that share a directory name each take their
  directory path instead.
- A file reached through several arguments is read once, under the first.
- A missing or unreadable path, or `--project`, `--package`, `--harness` or
  `--canonical` beside `--path`, stops the query with a message.

Files under `--path` are read as authored, never rendered, with lines as in
the files.
