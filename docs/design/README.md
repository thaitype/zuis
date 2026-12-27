# Design documents

These documents say what zuis keeps true and how its parts behave.

- [Principles](principles.md): the few rules the whole system keeps.
- [Specs](spec.md): the contracts of each crate.
- Catalogs (`catalog/`): the lists that tests read, such as the
  [security boundaries](catalog/security-boundaries.md).

The documents are a [typdoc](https://github.com/thaitype/typdoc) project. Run `typdoc validate`
to check them.

## Catalogs

A catalog is a Markdown file whose body is JSON, with no key: it is known by its path. It holds a
list that code and tests must agree with, and `explained_by` names the document that explains it.
The code names a guarantee's id with `@proves`, as it names a key with `@ref`
([Specs](spec.md#pointing-to-one-from-code)); the catalog names no code. A test reads the catalog
and never the prose, so the prose can be rewritten freely and the check rests on one place.

## Reviewing a change

- A change in behaviour changes its spec in the same change.
- A spec holds nothing the code already shows.
- A spec sits in the folder of the crate it describes.
- Every key a document points to exists.
- A design document names no source file and no test of zuis; the code names the key with `@ref`
  and a guarantee with `@proves`. A file that a user reads, builds or installs, such as
  `config.toml`, the runtime Dockerfile, the plugin or `api/openapi.json`, may be named: it is the
  interface of the product, not where code lives. So may a type or a trait that a spec defines.
- A change to a guarantee of a security boundary changes its catalog in the same change (`PRN-15`).
