# Principles

A principle is a rule that the whole system keeps. It lives in `principles/PRN-<n>.md`.

## When to write one

Write a principle when the rule holds in more than one crate, or when breaking it would harm the
user. A rule about one crate belongs in a spec. There should be few principles.

## Shape

- The rule, in bold, at the top.
- **Why**: the reason for the rule.
- **What follows**: what the rule requires of the system.
- **Where it stops**: what the rule does not cover.

## Status

| Status | Meaning |
| --- | --- |
| `draft` | proposed, not yet binding |
| `active` | binding |
| `superseded` | replaced; `superseded_by` names the replacement |

## Creating one

`typdoc new PRN "<title>" --set status=draft` picks the next number.

## Pointing to one from code

A comment names the key with a tag, such as `(@ref PRN-2)`, by the rules in
[Specs](spec.md#pointing-to-one-from-code).
