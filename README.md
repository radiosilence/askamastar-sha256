# askamastar

An Askama button and its Axum handler share a Rust declaration. Moving the route
changes the generated browser module without requiring a template edit.

## Quickstart

With stable Rust and Git installed, run the counter from a fresh checkout.
Cargo builds the server with both browser modules embedded.

```sh
git clone https://github.com/radiosilence/askamastar.git
cd askamastar
cargo run --example counter
```

Open <http://127.0.0.1:3000> and click **Add one**. The count updates in
place. Reload the page to see the same value. All visitors share the count
until you stop the server with Ctrl+C.

Follow `actions.increment` from the [button](templates/counter.html) to the
[handler](examples/counter.rs). The handler renders the same fragment for
the SSE patch that the page uses on first load.

## Before (Askama and Datastar)

The [counter](examples/counter.rs) renders a count and posts to an Axum handler
that returns the updated fragment over SSE. With plain Datastar, the route
appears in both the router and the template.

```rust
use askama_datastar::{require_datastar_on_post, script};
use axum::{Router, middleware, routing::{get, post}};

let app = Router::new()
    .route("/increment", post(increment))
    .route_layer(middleware::from_fn(require_datastar_on_post))
    .route("/datastar.js", get(script::serve))
    .route("/", get(page))
    .with_state(Counter::default());
```

Pass `script::url("/datastar.js")` as `script`. The indicator disables the
button while its request is in flight.

```html
<script type="module" src="{{ script }}"></script>
<button type="button"
        data-on:click="@post('/increment')"
        data-indicator="_busy"
        data-attr:disabled="$_busy">Add one</button>
```

## After (Askamastar)

Keep the same `increment` handler and count fragment. Declare the path once
and use the generated router for the POST and both scripts.

```rust
askamastar::actions! {
    Actions(Counter) {
        increment => "/increment",
    }
}

let app = Actions::router()
    .route("/", get(page))
    .with_state(Counter::default());
```

Pass `Actions::ALL` to the template as `actions` and `Actions::script()` as
`script`. Askama checks the field name when it compiles the template.

```html
<script type="module" src="{{ script }}"></script>
<button type="button" data-askamastar="{{ actions.increment }}">Add one</button>
```

Renaming `increment` without updating the template now fails at compile time.
The generated binding controls the button's disabled state.

## Integration

Mount `Actions::router()` at the site root and provide the declared state.
The router reserves `/askamastar/actions.js` and `/askamastar/datastar.js`.
The static module registers a Datastar attribute, including on buttons
introduced by patches. It disables the button until the request finishes.
Datastar handles the POST and applies the response.

## Scope

One action table per application, with fixed local POST paths. Use a button
whose disabled state belongs to the binding. The handler is responsible for
authorization. The Datastar request header check alone does not authenticate
a caller. The template checks action names only. Request bodies, patch targets
and arbitrary Datastar expressions remain outside that check.

Run `mise run check` for formatting, lint and tests.
