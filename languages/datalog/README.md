# Datalog on LAM

The Datalog frontend evaluates positive Datalog in `.dl` files with
semi-naive fixed-point evaluation.

## Usage

Run from the repository root:

```sh
cargo run -- examples/reachability.dl
cargo run --no-default-features --features datalog -- examples/reachability.dl --check
```

The first command runs [reachability.dl](../../examples/reachability.dl).
The cycle leads back to `a`, and the duplicate edge adds no extra answers.
The second query asks whether `a` can reach the disconnected vertex `e`.

```text
Y = a.
Y = b.
Y = c.
false.
```

The second command checks syntax and rule safety with only the Datalog
frontend enabled. It skips evaluation. Neither command writes a `.lam` file.

## A smaller graph

Save this as `path.dl` and run `cargo run -- path.dl`.

```prolog
edge(a,b). edge(b,c).
path(X,Y) :- edge(X,Y).
path(X,Z) :- path(X,Y), edge(Y,Z).
?- path(a,Y).
```

The query prints `Y = b.` and `Y = c.` once each. Facts must be ground.
Use lowercase identifiers for atoms, signed integers, uppercase variables
and a fresh `_` for each anonymous position. Every head variable must occur
in the body. This subset excludes function terms, negation and deletion.

## Embedding

`lam::datalog::Database::parse` accepts facts, rules and queries.
`evaluate` computes the least fixed point and returns sorted distinct output
lines per query. Use `insert` for additional ground facts and `saturate` before
reading `rows("path/2")`. Each round joins changes against a frozen snapshot.
The runtime schedules rules by changed input position. For a combination
with several new rows, the first such position owns the combination.
Earlier inputs range over old rows and later inputs range over all rows.
A failed round leaves its changes pending. The planner can use a unique
bound column to prove at most one match within the current snapshot.
Repeated output variables share a projection register. Each join streams
immutable rows into the shared loader and builds indexes for that frozen
view. Prolog keeps ordered alternatives, including duplicate answers.

For large relations, use `shared_rows("path/2")` to borrow the stored rows.
The original `rows` method caches a copy as vectors on first access.
See the [graph measurements](../../docs/GRAPH_OPTIMIZATION.md) for the cost of
loading and querying up to ten million facts.
