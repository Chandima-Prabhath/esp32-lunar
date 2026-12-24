// Copyright 2016 The Go Authors. All rights reserved.
// Use of this source code is governed by a BSD-style
// license that can be found in the LICENSE file.

// This is the allocation-bounded Ed25519 verification path adapted from the
// Go 1.15 ref10 implementation. The arithmetic is kept in fixed-size arrays;
// message hashing uses a fixed 320-byte transcript buffer. OTA manifests are
// limited to 256 bytes by the signed metadata format.
package ota

import (
	"esp32-wifi/ota/sha512"

	"esp32-wifi/ota/edwards25519"
)

func verifyManifestSignature(publicKey *[32]byte, message []byte, signature *[64]byte) bool {
	if len(message) > 256 || signature[63]&0xe0 != 0 {
		return false
	}

	var a edwards25519.ExtendedGroupElement
	var publicKeyBytes [32]byte
	copy(publicKeyBytes[:], publicKey[:])
	if !a.FromBytes(&publicKeyBytes) {
		return false
	}
	edwards25519.FeNeg(&a.X, &a.X)
	edwards25519.FeNeg(&a.T, &a.T)

	// SHA-512(R || A || M), with no hash.Hash interface or heap-backed
	// concatenation. The maximum transcript is 64 + 256 bytes.
	var transcript [64 + 256]byte
	copy(transcript[:32], signature[:32])
	copy(transcript[32:64], publicKey[:])
	copy(transcript[64:], message)
	digest := sha512.Sum512(transcript[:64+len(message)])

	var hReduced [32]byte
	edwards25519.ScReduce(&hReduced, &digest)

	var s [32]byte
	copy(s[:], signature[32:])
	if !edwards25519.ScMinimal(&s) {
		return false
	}

	var r edwards25519.ProjectiveGroupElement
	edwards25519.GeDoubleScalarMultVartime(&r, &hReduced, &a, &s)
	var checkR [32]byte
	r.ToBytes(&checkR)

	// Compare encoded R without creating a slice-backed helper or allocation.
	var diff byte
	for i := 0; i < len(checkR); i++ {
		diff |= checkR[i] ^ signature[i]
	}
	return diff == 0
}
