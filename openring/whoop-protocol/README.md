# whoop-protocol

The WHOOP strap's Bluetooth protocol as bytes: framing, the stored-history
hand-off, and the records' heart rate, beat intervals and motion. Pure, no
I/O, no dependencies. WHOOP 4.0 (`Family::Whoop4`) and WHOOP 5.0 / MG
(`Family::Whoop5`).

Not affiliated with or endorsed by WHOOP. For reading a strap you own.

## What a strap gives

A strap does no analysis. About once a second of wear it stores a record and
hands the backlog over when asked; recovery, strain and sleep stages are
computed on WHOOP's servers and are not on the strap. Open Ring's own
analysis has to work from these:

| | WHOOP 4.0 | WHOOP 5.0 / MG |
|---|---|---|
| Heart rate, 1 Hz | yes | yes |
| Beat-to-beat intervals | yes (ms) | yes (1/1024 s) |
| Gravity (wrist orientation) | yes | yes |
| Step count | no | yes |
| Skin temperature | raw counts only | yes (°C) |
| Blood oxygen | raw red/IR counts only | in optical records, not read here |

## Contract

```text
notification ─▶ Reassembler::push ─▶ frame ─▶ frame::decode ─▶ inner packet
inner packet ─▶ PacketType::of
             ─▶ Drain::feed ─▶ Step::Chunk ─▶ (store it) ─▶ Chunk::stored ─▶ Ack
             ─▶ record::decode ─▶ Sample
command::*   ─▶ a whole frame, ready to write
```

- **Store, then acknowledge.** Acknowledging a chunk lets the strap forget
  it. `command::history_ack` takes an `Ack`, and only `Chunk::stored` makes
  one.
- **Only safe commands exist.** `command` is an allow-list (hello, battery,
  data range, send/abort/acknowledge history). There is no way to send a
  bare opcode, so nothing here can erase history, reboot a strap, write
  firmware or leave its sensor lit.
- **Nothing is lost by not being understood.** `record::decode` gives `None`
  for a layout it does not read; a `Chunk` keeps every packet whole, and the
  caller stores those.
- **One `Reassembler` per characteristic per connection.**

## How sure each part is

| Part | Basis |
|---|---|
| WHOOP 4 envelope and commands | rebuilt byte for byte against an HCI-snoop capture of a session opening (in the tests) |
| WHOOP 5 envelope and hello | rebuilt byte for byte against the captured hello (in the tests) |
| History markers and the acknowledgement | two independent public decoders agree; not yet run against a strap from here |
| Record fields | the fields two public decoders agree on; tests build records to their tables, **not** from captures |
| Reassembly | property-style tests: any cut of a stream, any mid-frame join |

Nothing in this crate has talked to a strap yet. The first capture from a
real one should become test vectors here.

Open questions:

- Whether a WHOOP 4 wants its inner packet padded to four bytes (one public
  decoder pads, one does not). Every command built here is four-aligned, so
  the answer does not change what is sent.
- The rest of a WHOOP 4 record (raw optical, temperature and ambient counts)
  and a WHOOP 5's optical, IMU and queued layouts.
- Command replies (battery, data range, hello) and the clock commands, which
  differ by family.

## Sources

The protocol facts come from public reverse-engineering work; the code is
written here.

- [OpenStrap/research](https://github.com/OpenStrap/research) (MIT): the
  WHOOP 4.0 protocol reference and the captured command frames.
- [eugenehp/whoop-rs](https://github.com/eugenehp/whoop-rs) (Apache-2.0):
  the WHOOP 5.0 / MG envelope, the history hand-off's ordering rule and the
  layout-18 field table.
