# birchfeed

The [Birchfeed](https://birchfeed.app) News Stream in your terminal: a live,
view-only column of the newest articles from every feed you subscribe to.
Leave it running in a corner of your screen (or a tmux pane) and watch
headlines arrive.

```
 Birchfeed                                ● Updated just now
 ─ Just now ────────────────────────────────────────────────
 ▸ Native app propaganda is working           Birchtree · 2h
 ─ 15 minutes ago ──────────────────────────────────────────
   Nintendo announces a thing                 The Verge · 40m
   A deep dive into HDR screenshots          Six Colors · 1h
```

Like the web stream, it is deliberately view-only: nothing is marked read,
and the reader stays where history lives. Articles open in your browser.

## Install

With [Homebrew](https://brew.sh) (macOS or Linux):

```sh
brew install mattbirchler/tap/birchfeed
```

Or with npm (Node 26+):

```sh
npm install -g @mattbirchler/birchfeed
```

## Connect your account

Create an app token in Birchfeed under Settings, then:

```sh
birchfeed auth
```

The token is stored in the macOS Keychain, or in
`~/.config/birchfeed/config.json` (readable only by you) on Linux. Set
`BIRCHFEED_TOKEN` to override both, and pass `--server` if you self-host.

## Use

```sh
birchfeed              # the live stream (bf works too)
birchfeed --once       # print the current stream and exit
birchfeed --json       # one JSON entry per line, for pipes
birchfeed --plain      # tab-separated: insertedAt, feed, title, url
birchfeed --folder 3   # one folder only (the id from the web stream's ?folder= URL)
birchfeed --pane       # start with the reading pane open

```

Keys in the live stream:

| Key | Action |
|-----|--------|
| `↑` / `↓` (or `k` / `j`) | Move the selection |
| `Enter` | Open the article in your browser |
| `p` | Toggle the reading pane (article text beside the list) |
| `Space` / `b` | Page the reading pane down / up |
| `c` | Copy the link |
| `q` (or `s`) | Save to Quick Reads, same key as the web stream |
| `g` | Jump to the top and let held articles in |
| `r` | Refresh now |
| `Esc` (or `Ctrl-C`) | Quit |

The save key checks your Quick Reads connection when the stream starts: with
one connected it appears in the footer and saves instantly; without one it
tells you to connect Quick Reads in Birchfeed Settings.

New articles land one per second, newest on top, grouped under headings that
say when they reached you. If you have scrolled down to read, arrivals wait
in a pill at the top right until you press `g`, so nothing moves under you.

## Design

The CLI speaks Birchfeed's design language: no accent color, hierarchy from
ink weight and hairline rules, with color reserved for meaning (the status
dot, the gold saved seal, a new arrival's brief green mark). It uses
truecolor where your terminal supports it, falls back to 256 colors or the
basic palette where it does not, and honors `NO_COLOR`. Long articles in the
reading pane get a quiet scroll thumb; while connecting or reconnecting the
status dot becomes a spinner.

## How it stays current

The stream polls the Birchfeed API every 30 seconds (a cheap count first,
articles only when there are any) and backs off during outages. The status
dot tells the truth: green is live, yellow is reconnecting, red is offline.

## Development

Plain TypeScript run natively by Node 26+, no dependencies, no build step.

```sh
node --test test/*.test.ts
node bin/birchfeed.ts help
```

A Rust port lives in `rust/`. It's a single native binary with the same commands, flags, and output.

```sh
cd rust
cargo test
cargo run --release -- --once
```

## License

MIT
