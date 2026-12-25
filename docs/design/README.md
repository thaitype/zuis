# Design documents

These documents say what zuis keeps true and how its parts behave.

- [Principles](principles.md): the few rules the whole system keeps.
- [Specs](spec.md): the contracts of each crate.

The documents are a [typdoc](https://github.com/thaitype/typdoc) project. Run `typdoc validate`
to check them.

## Reviewing a change

- A change in behaviour changes its spec in the same change.
- A spec holds nothing the code already shows.
- A spec sits in the folder of the crate it describes.
- Every key a document points to exists.
