# askamastar

An Askama button and its Axum handler share a Rust declaration. Moving the route
changes the generated browser module without requiring a template edit.

```rust
askamastar::actions! {
    Actions(Counter) {
        increment => "/increment",
    }
}
```

Pass `Actions::ALL` to the template as `actions` and `Actions::script()` as
`script`. Askama checks the field name when it compiles the template.

```html
<script type="module" src="{{ script }}"></script>
<button type="button" data-askamastar="{{ actions.increment }}">Add one</button>
```

Mount `Actions::router()` at the site root and provide the declared state.
The router reserves `/askamastar/actions.js` and `/askamastar/datastar.js`.
The static module registers a Datastar attribute, including on buttons
introduced by patches. It disables the button until the request finishes.
Datastar handles the POST and applies the response.

Run `cargo run --example counter` and open <http://127.0.0.1:3000>.
The [counter](examples/counter.rs) shares one in-memory count across visitors.
The same fragment renders the initial count and subsequent SSE patches.

## Scope

One action table per application, with fixed local POST paths. Use a button
whose disabled state belongs to the binding. The handler is responsible for
authorization. The Datastar request header check alone does not authenticate
a caller. The template checks action names only. Request bodies, patch targets
and arbitrary Datastar expressions remain outside that check.

Run `mise run check` for formatting, lint and tests.
