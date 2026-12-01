# Paragraph similarity

Henia finds repeated paragraphs three ways: exact copies of the normalized
Markdown, shared word shingles, and closeness under local Model2Vec embeddings.
The [lint rules](lint-rules.md#similarity) use all three, and
[henia query](query.md) exposes the last two as `near`, `overlap` and `similar`.
The measures and the rules that use them come from satz.

Two paragraphs that say nearly the same thing:

```bash
git init review-skills && cd review-skills
mkdir -p .henia/skills/review
cat > .henia/skills/review/SKILL.md <<'EOF'
---
name: review
description: Review changed code.
---

# Review

Inspect every changed function and report concrete failures with enough context to reproduce the problem.

## Checklist

Inspect every changed function and report each concrete failure with enough context to reproduce it.
EOF
```

```console
$ henia query '(paragraph :node ?n :text ?t) @a (paragraph :node (after ?n) :text (near ?t 0.3 @s)) @b' --sort '-@s'
@a  review#review  L3  paragraph  Inspect every changed function and report concrete failures with enough context…
@s  0.3684210526315789
@b  review#checklist  L7  paragraph  Inspect every changed function and report each concrete failure with enough con…
$ henia query '(paragraph :node ?n :text ?t) @a (paragraph :node (after ?n) :text (overlap ?t 0.3 @s)) @b' --sort '-@s'
@a  review#review  L3  paragraph  Inspect every changed function and report concrete failures with enough context…
@s  0.5384615384615384
@b  review#checklist  L7  paragraph  Inspect every changed function and report each concrete failure with enough con…
```

## Lexical measures

`near` is the Jaccard similarity of the two paragraphs' three-word shingles,
following the [shingling approach in Introduction to Information
Retrieval](https://nlp.stanford.edu/IR-book/html/htmledition/near-duplicates-and-shingling-1.html).
`overlap` is containment: the share of the smaller shingle set that the other
paragraph holds, which catches a paragraph copied into a longer one. Henia
intersects the shingle sets exactly, with no MinHash approximation. The book's
thresholds are tuned for web pages and are not Henia's paragraph defaults.

## Semantic measure

`similar` is the cosine similarity of the two paragraphs' Model2Vec
embeddings. Inference runs in process through satz, with
[model2vec-rs](https://github.com/MinishLab/model2vec-rs), on a model on
disk: Henia downloads no weights and calls no service. `--model` names the
model for a query, either a directory holding `config.json`,
`tokenizer.json` and `model.safetensors`, or a Hugging Face repo id resolved
in the local Hugging Face cache, as [lint](lint-rules.md#similarity) resolves
`model`. Without `--model`, the query reads `[lint.semantic] model` or
`model_path` from `henia.toml`.

```console
$ henia query '(paragraph :node ?n :text ?t) @a (paragraph :node (after ?n) :text (similar ?t 0.5 @s)) @b' --model ~/models/potion-retrieval-32M
@a  review#review  L3  paragraph  Inspect every changed function and report concrete failures with enough context…
@s  0.9452942586610614
@b  review#checklist  L7  paragraph  Inspect every changed function and report each concrete failure with enough con…
```

A model that does not load stops the query with exit status 2; a
`(similar …)` comparison with no model configured prints that it needs one.

## Local model evidence

A smoke check ran the in-process backend on local weights, with no service and
no download:

- Model: `minishlab/potion-retrieval-32M`
- Snapshot: `6fc8051fab2a1e0ee76689cf08c853792ac285e7`
- Dimensions: 512
- Runtime: model2vec-rs through satz

Anchor paragraph:

> Inspect every changed function and report concrete failures with enough context to reproduce the problem.

| Comparison | Cosine with anchor |
|---|---:|
| “Examine modified routines, identify reproducible defects, and explain each issue clearly so another developer can investigate it.” | 0.3832 |
| “Prepare the vegetable broth by simmering chopped carrots and onions together in a large covered pot.” | below 0 |
| “Do not inspect changed functions or report failures, and never provide steps to reproduce the problem.” | 0.7039 |

Three pairs make a smoke test, not a benchmark. They show real local inference
separating a paraphrase from unrelated text, and they show the weakness: the
negated sentence scores highest. A threshold of 0.85 would miss the paraphrase
here. Thresholds do not carry over between embedding models, or from lexical
measures to cosine similarity.

## Reproduce

Write the four paragraphs to a file and score each against the first, with
the model directory as `--model`:

```bash
cat > pairs.md <<'EOF'
# Pairs

Inspect every changed function and report concrete failures with enough context to reproduce the problem.

Examine modified routines, identify reproducible defects, and explain each issue clearly so another developer can investigate it.

Prepare the vegetable broth by simmering chopped carrots and onions together in a large covered pot.

Do not inspect changed functions or report failures, and never provide steps to reproduce the problem.
EOF
```

```console
$ henia query '(paragraph :contains "inspect every" :node ?n :text ?t) @a (paragraph :node (after ?n) :text (similar ?t 0.0001 @s)) @b' --path pairs.md --model ~/models/potion-retrieval-32M --count
2
```

The unrelated paragraph scores below every positive threshold, so two rows
remain; `--json` prints each score.

Henia's own tests use a tiny synthetic Model2Vec fixture that exercises the
real loader, tokenizer, pooling and diagnostics. It tests the integration, not
linguistic quality. Lexical and semantic regression cases live with the
measures in satz.

To tune thresholds for your own skills, keep accepted and rejected paragraph
pairs side by side and tune each measure separately. Among the rejected pairs,
include negation, changed tool restrictions, numbers, shared boilerplate and
short instructions. A semantic finding stays a review suggestion however high
it scores.
