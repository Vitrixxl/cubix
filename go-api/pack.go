package main

// A page of the change feed as the native app takes it (`/api/sync?packed=1`): the rows of the JSON page, all their
// fields, in about a third of what that page weighs once gzipped. An arithmetic coder writes them bit by bit, each at
// the odds learnt from the bits already met in the same place: a field that seldom changes costs next to nothing, a
// scramble's letter follows from the three before it. The app reads it in native/core/src/pack.rs: whatever changes
// here changes there, under another number than `packed=1` (tests/fixtures/sync-page.bin holds both to it).

import (
	"maps"
	"math/bits"
	"slices"
	"strings"
	"time"
)

// packed: an answer already written, sent as it is (writeResult).
type packed []byte

const packedType = "application/x-qbix-pack"

const (
	packLimit = 30 // after that many bits a place's odds move as slowly as they will
	packTime  = "2006-01-02T15:04:05.000Z"
)

// packSlots: the size of the odds' table, a power of two, the page's first byte: two megabytes for a full page, 128 KB for
// the few solves of a day.
func packSlots(changes int) int {
	if changes > 500 {
		return 19
	}
	return 15
}

// What a value is written as.
const (
	packInt = iota
	packAt
	packText
	packJSON
)

// Which part of a field a bit belongs to.
const (
	packSame = iota
	packKind
	packSign
	packDigit
	packSize
	packHead
	packByte
	packParts
)

// A text's length counts as a field of its own, past every other.
const packLengths = 1 << 10

type packer struct {
	low, high uint32
	out       []byte
	slots     int
	odds      []packOdds
}

// packOdds: the odds of a one, over 2^16, its first bit flipped so that a new table, all zeros, holds even ones; how many
// bits set them.
type packOdds struct{ one, seen uint16 }

// packRates: how far the next bit moves them, by how many did.
var packRates = func() (rates [packLimit + 1]uint32) {
	for n := range rates {
		rates[n] = 131072 / uint32(2*n+3)
	}
	return
}()

// packContext: a place of its own for a field's part, given what came before.
func packContext(field, part int, before uint32) uint32 {
	return (uint32(field*packParts+part+1)*0x9E3779B1 ^ before) * 0x85EBCA6B
}

// line: the sixteen odds, side by side in memory, of the four bits after `node` there.
func (p *packer) line(context, node uint32) uint32 {
	return (context ^ node*0x9E3779B1) * 0xC2B2AE35 >> (32 - p.slots) &^ 15
}

func (p *packer) code(one bool, odds uint32) {
	middle := p.low + uint32(uint64(p.high-p.low)*uint64(odds)>>16)
	if one {
		p.high = middle
	} else {
		p.low = middle + 1
	}
	for (p.low^p.high)>>24 == 0 {
		p.out = append(p.out, byte(p.high>>24))
		p.low, p.high = p.low<<8, p.high<<8|255
	}
}

func (p *packer) bit(slot uint32, one bool) {
	at := &p.odds[slot]
	odds, rate := uint32(at.one^0x8000), packRates[at.seen]
	p.code(one, odds)
	if one {
		odds += (65535 - odds) * rate >> 16
	} else {
		odds -= odds * rate >> 16
	}
	at.one = uint16(min(max(odds, 32), 65535-32)) ^ 0x8000
	if at.seen < packLimit {
		at.seen++
	}
}

// tree writes the low `size` bits of a value, each at odds of its own after those above it.
func (p *packer) tree(context, value uint32, size int) {
	node := uint32(1)
	for size > 0 {
		line, at := p.line(context, node), uint32(1)
		for i := 0; i < 4 && size > 0; i++ {
			size--
			one := value >> size & 1
			p.bit(line+at, one == 1)
			at = at<<1 | one
			node = node<<1 | one
		}
	}
}

// number: its sign, its last digit (times kept to the hundredth end in 0), then the size of the rest and its bits, the
// first three after the leading one at learnt odds, those below at even ones.
func (p *packer) number(field int, v int64) {
	p.tree(packContext(field, packSign, 0), uint32(uint64(v)>>63), 1)
	u := uint64(v)
	if v < 0 {
		u = -u
	}
	p.tree(packContext(field, packDigit, 0), uint32(u%10), 4)
	u /= 10
	size := bits.Len64(u)
	p.tree(packContext(field, packSize, 0), uint32(size), 6)
	for i := size - 2; i >= 0; i-- {
		if one := u>>i&1 == 1; i >= size-4 {
			p.bit(p.line(packContext(field, packHead, uint32(size)), 1)+uint32(u>>(i+1)), one)
		} else {
			p.code(one, 1<<15)
		}
	}
}

// text: its length, then its bytes, each after the three before it (two after a digit, which says little of the third).
func (p *packer) text(field int, s string) {
	p.number(field+packLengths, int64(len(s)))
	before := uint32(0)
	for i := range len(s) {
		p.tree(packContext(field, packByte, before), uint32(s[i]), 8)
		before = before<<8 | uint32(s[i])
		if s[i] >= '0' && s[i] <= '9' {
			before &= 0xFFFF
		} else {
			before &= 0xFFFFFF
		}
	}
}

// packField: what a field's values are written against: the last one, and the texts met.
type packField struct {
	context int
	// An id: written as its distance from the one before.
	steps  bool
	last   any
	number int64
	texts  map[string]int
}

func (p *packer) value(f *packField, v any) {
	same := jsonEqual(v, f.last)
	p.bit(p.line(packContext(f.context, packSame, 0), 1), same)
	if same {
		return
	}
	f.last = v
	kind, n, text := packJSON, int64(0), ""
	if i, ok := asInt(v); ok {
		kind, n = packInt, i
	} else if s, ok := asStr(v); ok {
		kind, text = packText, s
		if at, err := time.Parse(packTime, s); err == nil && at.Format(packTime) == s {
			kind, n = packAt, at.UnixMilli()
		}
	} else {
		text = encodeJSON(v)
	}
	p.tree(packContext(f.context, packKind, 0), uint32(kind), 2)
	switch {
	case kind == packAt, kind == packInt && f.steps:
		p.number(f.context, n-f.number)
		f.number = n
	case kind == packInt:
		p.number(f.context, n)
	default:
		// A text met already is named by how many others came since it first did.
		if i, ok := f.texts[text]; ok {
			p.number(f.context, int64(len(f.texts)-i))
			return
		}
		p.number(f.context, 0)
		f.texts[text] = len(f.texts)
		p.text(f.context, text)
	}
}

// packPage writes a page: the ids given to the operations uploaded with it, in their order (0: none), then the changes.
func packPage(ids []int64, page M) packed {
	changes, _ := asArray(page["changes"])
	slots := packSlots(len(changes))
	p := &packer{high: 1<<32 - 1, out: []byte{byte(slots)}, slots: slots, odds: make([]packOdds, 1<<slots)}
	fields := 0
	field := func(name string) *packField {
		fields++
		return &packField{context: fields, steps: name == "id" || strings.HasSuffix(name, "_id"), texts: map[string]int{}}
	}
	head, id, kind, names, there := field(""), field("id"), field(""), field(""), field("")
	p.value(head, page["cursor"])
	p.value(head, page["more"])
	p.value(head, int64(len(ids)))
	p.value(head, int64(len(changes)))
	for _, n := range ids {
		p.value(id, n)
	}
	// A kind's fields, named before its first row: every row of a table has them all.
	type column struct {
		name string
		*packField
	}
	tables := map[string][]column{}
	for _, change := range changes {
		table := str(idx(change, "kind"))
		p.value(kind, table)
		row, kept := asObject(idx(change, "value"))
		p.value(there, kept)
		if !kept {
			p.value(id, idx(change, "id"))
			continue
		}
		columns, known := tables[table]
		if !known {
			for _, name := range slices.Sorted(maps.Keys(row)) {
				columns = append(columns, column{name, field(name)})
			}
			tables[table] = columns
			p.value(head, int64(len(columns)))
			for _, c := range columns {
				p.value(names, c.name)
			}
		}
		for _, c := range columns {
			p.value(c.packField, row[c.name])
		}
	}
	return append(p.out, byte(p.high>>24))
}
