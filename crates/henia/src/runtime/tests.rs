use super::Delivered;

/// Runs each preload as henia-go's unsandboxed `echo` test runner would.
fn echoed(command: &str) -> Option<Delivered> {
    let output = match command {
        "echo main" => "main\n",
        "echo a" => "a\n",
        "echo e" => "e\n",
        "echo one\necho two" => "one\ntwo\n",
        "echo '```'" => "```\n",
        _ => return None,
    };
    Some(Delivered::Ran(output.to_owned()))
}

/// Answers henia's own commands as henia-go's `Context.Resolve` does, and
/// runs the rest.
fn resolved(command: &str) -> Option<Delivered> {
    match command {
        "henia slots a" => Some(Delivered::Resolved(
            "- `a`: `henia show 'x#a'`\n".to_owned(),
        )),
        "henia context x" => Some(Delivered::Resolved(String::new())),
        other => echoed(other),
    }
}

#[test]
fn expand() {
    let run = |body: &str| super::expand(body, |preload| echoed(preload.command().as_str()));
    assert_eq!(
        run(
            "# S\n\n- Branch: !`echo main`\n- Next\n\nInline !`echo a` and text.\n\n```!\necho one\necho two\n```\n\nKeep `!date` and `` !`date` ``.\n"
        ),
        "# S\n\n- Branch:\n  ```text\n  $ echo main\n  main\n  ```\n- Next\n\nInline\n```text\n$ echo a\na\n```\nand text.\n\n```text\n$ echo one\n> echo two\none\ntwo\n```\n\nKeep `!date` and `` !`date` ``.\n",
        "inline, list-item and block preloads splice their echoed output"
    );
    assert_eq!(
        run("!`echo '```'`\n"),
        "````text\n$ echo '```'\n```\n````\n",
        "the fence outgrows the output's backticks"
    );
    assert_eq!(
        run("Slot providers:\n\n!`echo a`\n\n# Next\n"),
        "Slot providers:\n\n```text\n$ echo a\na\n```\n\n# Next\n",
        "a preload on its own paragraph"
    );

    let answer = |body: &str| super::expand(body, |preload| resolved(preload.command().as_str()));
    assert_eq!(
        answer(
            "# S\n\nSlots:\n\n!`henia slots a`\n\n- Item: !`henia slots a`\n\nNone:\n\n!`henia context x`\n\n```!\nhenia slots a\n```\n\nEnd !`echo e`\n"
        ),
        "# S\n\nSlots:\n\n- `a`: `henia show 'x#a'`\n\n- Item: `a`: `henia show 'x#a'`\n\nNone:\n\n- `a`: `henia show 'x#a'`\n\nEnd\n```text\n$ echo e\ne\n```\n",
        "own commands splice their answers raw; an empty answer drops its paragraph"
    );
    assert_eq!(
        answer("```!\nhenia slots a\n```\n"),
        "- `a`: `henia show 'x#a'`\n",
        "an own command's block is its answer"
    );
    assert_eq!(
        super::expand("A !`henia slots a` and !`date`\n", |preload| {
            match preload.command().as_str() {
                "henia slots a" => resolved("henia slots a"),
                _ => None,
            }
        }),
        "A `a`: `henia show 'x#a'` and !`date`\n",
        "a preload nothing delivers stays as written"
    );
}
