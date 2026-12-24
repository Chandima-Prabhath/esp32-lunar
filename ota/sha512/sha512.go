// Copyright 2009 The Go Authors. All rights reserved.
// Use of this source code is governed by a BSD-style
// license that can be found in the LICENSE file.

// Package sha512 implements the fixed-state SHA-512 hash used by OTA
// signature verification. It is derived from Go 1.15 crypto/sha512 and
// intentionally exposes only Sum512, avoiding hash.Hash interface allocation.
package sha512

import "encoding/binary"

const (
	Size = 64
	BlockSize = 128
	chunk = 128
	init0 = 0x6a09e667f3bcc908
	init1 = 0xbb67ae8584caa73b
	init2 = 0x3c6ef372fe94f82b
	init3 = 0xa54ff53a5f1d36f1
	init4 = 0x510e527fade682d1
	init5 = 0x9b05688c2b3e6c1f
	init6 = 0x1f83d9abfb41bd6b
	init7 = 0x5be0cd19137e2179
)

type digest struct {
	h [8]uint64
	x [chunk]byte
	nx int
	len uint64
}

func (d *digest) Reset() {
	d.h[0] = init0
	d.h[1] = init1
	d.h[2] = init2
	d.h[3] = init3
	d.h[4] = init4
	d.h[5] = init5
	d.h[6] = init6
	d.h[7] = init7
	d.nx = 0
	d.len = 0
}

func (d *digest) Write(p []byte) (int, error) {
	nn := len(p)
	d.len += uint64(nn)
	if d.nx > 0 {
		n := copy(d.x[d.nx:], p)
		d.nx += n
		if d.nx == chunk {
			block(d, d.x[:])
			d.nx = 0
		}
		p = p[n:]
	}
	if len(p) >= chunk {
		n := len(p) &^ (chunk - 1)
		block(d, p[:n])
		p = p[n:]
	}
	if len(p) > 0 {
		d.nx = copy(d.x[:], p)
	}
	return nn, nil
}

func (d *digest) checkSum() [Size]byte {
	length := d.len
	var tmp [128]byte
	tmp[0] = 0x80
	if length%128 < 112 {
		d.Write(tmp[0 : 112-length%128])
	} else {
		d.Write(tmp[0 : 128+112-length%128])
	}
	length <<= 3
	binary.BigEndian.PutUint64(tmp[0:], 0)
	binary.BigEndian.PutUint64(tmp[8:], length)
	d.Write(tmp[0:16])
	if d.nx != 0 {
		panic("sha512: internal buffer not empty")
	}
	var sum [Size]byte
	binary.BigEndian.PutUint64(sum[0:], d.h[0])
	binary.BigEndian.PutUint64(sum[8:], d.h[1])
	binary.BigEndian.PutUint64(sum[16:], d.h[2])
	binary.BigEndian.PutUint64(sum[24:], d.h[3])
	binary.BigEndian.PutUint64(sum[32:], d.h[4])
	binary.BigEndian.PutUint64(sum[40:], d.h[5])
	binary.BigEndian.PutUint64(sum[48:], d.h[6])
	binary.BigEndian.PutUint64(sum[56:], d.h[7])
	return sum
}

func Sum512(data []byte) [Size]byte {
	var d digest
	d.Reset()
	d.Write(data)
	return d.checkSum()
}

func block(d *digest, p []byte) {
	blockGeneric(d, p)
}
