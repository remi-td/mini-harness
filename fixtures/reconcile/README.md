# Reconcile signed cents

Pass two signed 64-bit integer amounts as a single argument `expected,actual`.
The program prints actual minus expected and reports arithmetic overflow as an error.

```sh
cargo test --locked --workspace
cargo run --locked -- 30,10
```
