---
title: Keys, size and interrupt of Claude Code
status: active
follows: [PRN-2, PRN-3, PRN-5]
---

## Keys

A `claude-code` bot refuses `C-z` (`key_not_allowed`), and nothing of that request is typed: Ctrl+Z
suspends Claude Code, after which the bot takes no more input. Other kinds take it.

## The size of the pane

Each resize makes Claude Code draw again, and lines repeat in the history of the terminal (measured
on 2.1.353). The transcript is not affected. The rules of a resize are in `CORE-5`.

## Interrupt

The key that ends a turn of Claude Code is `Escape`. The rules of an interrupt are in `CORE-5`.
