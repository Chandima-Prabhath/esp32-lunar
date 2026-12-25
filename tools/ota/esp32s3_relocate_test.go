package main

import (
	"bytes"
	"crypto/sha256"
	"encoding/binary"
	"testing"

	"esp32-wifi/internal/boardprofile"
	fwota "esp32-wifi/ota/v2"
)

func makeS3RelocatorFixture(t *testing.T) ([]byte, esp32s3ELFLayout, boardprofile.Profile) {
	t.Helper()
	const (
		dataAddress = uint32(0x3FC80000)
		iramAddress = uint32(0x40370000)
		iromStart   = uint32(0x42000F80)
		dromStart   = uint32(0x3C0125E0)
	)
	data := make([]byte, 8)
	iram := []byte{1, 2, 3, 4, 5, 6, 7, 8}
	image := make([]byte, 24)
	image[0], image[1] = 0xE9, 3
	appendSegment := func(address uint32, payload []byte) {
		header := make([]byte, 8)
		binary.LittleEndian.PutUint32(header[:4], address)
		binary.LittleEndian.PutUint32(header[4:], uint32(len(payload)))
		image = append(image, header...)
		image = append(image, payload...)
	}
	appendSegment(dataAddress, data)
	appendSegment(iramAddress, iram)
	// Match the pinned TinyGo fixture's 0x0F80 RAM-image end so the
	// standalone IROM payload begins exactly where the linker expects.
	appendSegment(0x40371000, make([]byte, 0xF10))
	off := (len(image) + 16) &^ 15
	for len(image) < off-1 {
		image = append(image, 0)
	}
	checksum := byte(0xEF)
	for _, value := range data {
		checksum ^= value
	}
	for _, value := range iram {
		checksum ^= value
	}
	image = append(image, checksum)
	digest := sha256.Sum256(image)
	image = append(image, digest[:]...)
	hashEnd := len(image)
	iromOffset := offsetForESP32S3VMA(hashEnd, iromStart)
	dromOffset := offsetForESP32S3VMA(iromOffset+16, dromStart)
	for len(image) < iromOffset {
		image = append(image, 0)
	}
	iromData := bytes.Repeat([]byte{0xA5}, 0x1658)
	image = append(image, iromData...)
	for len(image) < dromOffset {
		image = append(image, 0)
	}
	dromData := bytes.Repeat([]byte{0x5A}, 12)
	image = append(image, dromData...)

	layout := esp32s3ELFLayout{
		iromFlashAddrSymbol: dataAddress,
		dromFlashAddrSymbol: dataAddress + 4,
		ramImageSize:        uint32(hashEnd),
		iromStart:           iromStart,
		iromEnd:             iromStart + uint32(len(iromData)),
		dromStart:           dromStart,
		dromEnd:             dromStart + uint32(len(dromData)),
		flashDataPhys:       0x400000,
	}
	binary.LittleEndian.PutUint32(image[24+8:24+12], uint32(iromOffset)&^(esp32s3PageSize-1))
	binary.LittleEndian.PutUint32(image[24+12:24+16], uint32(dromOffset)&^(esp32s3PageSize-1))
	// The two address words were patched after the first digest; rebuild the
	// checksum and hash exactly as TinyGo does for its ESP image.
	segments, hashOffset, hashEnd, err := parseESPImageRAM(image)
	if err != nil {
		t.Fatal(err)
	}
	checksum = 0xEF
	for _, segment := range segments {
		for _, value := range image[segment.dataOffset : segment.dataOffset+int(segment.length)] {
			checksum ^= value
		}
	}
	image[hashOffset-1] = checksum
	digest = sha256.Sum256(image[:hashOffset])
	copy(image[hashOffset:hashEnd], digest[:])

	profile := boardprofile.Profile{
		Platform: "esp32s3", FlashCapacityBytes: 16 * 1024 * 1024,
		FlashDataOffsetBytes: 0x400000, FlashDataSizeBytes: 0x400000,
	}
	return image, layout, profile
}

func TestESP32S3RelocatorMovesIROMDROMAndRehashes(t *testing.T) {
	image, layout, profile := makeS3RelocatorFixture(t)
	slot, slotSize := uint32(0x10000), uint32(0x40000)
	relocated, err := relocateESP32S3(image, layout, profile, slot, slotSize)
	if err != nil {
		t.Fatal(err)
	}
	segments, hashOffset, hashEnd, err := parseESPImageRAM(relocated)
	if err != nil {
		t.Fatal(err)
	}
	if err := verifyESPImageRAMIntegrity(relocated, segments, hashOffset); err != nil {
		t.Fatal(err)
	}
	finalIROM := offsetForESP32S3VMA(hashEnd+fwota.ImageDescriptorSize, layout.iromStart)
	finalDROM := offsetForESP32S3VMA(finalIROM+int(layout.iromEnd-layout.iromStart), layout.dromStart)
	iromAddr, err := s3ImageSegmentWord(relocated, segments, layout.iromFlashAddrSymbol)
	if err != nil {
		t.Fatal(err)
	}
	dromAddr, err := s3ImageSegmentWord(relocated, segments, layout.dromFlashAddrSymbol)
	if err != nil {
		t.Fatal(err)
	}
	if want := slot + uint32(finalIROM)&^(esp32s3PageSize-1); iromAddr != want {
		t.Fatalf("IROM flash address %#x, want %#x", iromAddr, want)
	}
	if want := slot + uint32(finalDROM)&^(esp32s3PageSize-1); dromAddr != want {
		t.Fatalf("DROM flash address %#x, want %#x", dromAddr, want)
	}

	var descriptor [fwota.ImageDescriptorSize]byte
	copy(descriptor[:], []byte("LUNARIMG"))
	packaged, err := insertImageDescriptor(relocated, descriptor)
	if err != nil {
		t.Fatal(err)
	}
	verifyImageChecksumAndHash(t, packaged)
	if !bytes.Equal(packaged[finalIROM:finalIROM+int(layout.iromEnd-layout.iromStart)], bytes.Repeat([]byte{0xA5}, int(layout.iromEnd-layout.iromStart))) {
		t.Fatal("IROM payload did not land at the descriptor-adjusted offset")
	}
	if !bytes.Equal(packaged[finalDROM:finalDROM+int(layout.dromEnd-layout.dromStart)], bytes.Repeat([]byte{0x5A}, 12)) {
		t.Fatal("DROM payload did not land at the descriptor-adjusted offset")
	}
}

func TestESP32S3RelocatorRejectsCorruptImageAndUnsafeSlot(t *testing.T) {
	image, layout, profile := makeS3RelocatorFixture(t)
	corrupt := append([]byte(nil), image...)
	corrupt[40] ^= 0x80
	if _, err := relocateESP32S3(corrupt, layout, profile, 0x10000, 0x40000); err == nil {
		t.Fatal("corrupt ESP image accepted")
	}
	if _, err := relocateESP32S3(image, layout, profile, 0x10001, 0x40000); err == nil {
		t.Fatal("unaligned OTA slot accepted")
	}
	if _, err := relocateESP32S3(image, layout, profile, 0x400000, 0x40000); err == nil {
		t.Fatal("OTA slot overlapping shared flash data accepted")
	}
}

func TestESP32S3ELFLayoutRejectsMismatchedPartition(t *testing.T) {
	profile := boardprofile.Profile{
		Platform: "esp32s3", FlashCapacityBytes: 16 * 1024 * 1024,
		FlashDataOffsetBytes: 0x400000, FlashDataSizeBytes: 0x400000,
	}
	layout := esp32s3ELFLayout{
		ramImageSize: 0x1000,
		iromStart: 0x42000F80, iromEnd: 0x420025D8,
		dromStart: 0x3C0125E0, dromEnd: 0x3C01280C,
		iromMMUPages: 1, dromMMUIndex: 1, dromMMUPages: 1,
		flashDataPhys: 0x400000, flashDataPhysEnd: 0x800000,
		flashDataStart: 0x3C020000, flashDataEnd: 0x3C420000,
		flashDataMMUIndex: 2, flashDataMMUPages: 64,
	}
	if err := validateESP32S3ELFLayout(layout, profile); err != nil {
		t.Fatalf("valid synthetic S3 linker layout rejected: %v", err)
	}
	layout.flashDataPhys = 0x300000
	if err := validateESP32S3ELFLayout(layout, profile); err == nil {
		t.Fatal("ELF flash data partition differing from profile was accepted")
	}
}

func TestValidateS3RAMSectionDataAllowsOnlyMMUPageRelocations(t *testing.T) {
	const dataAddress = uint32(0x3FC80000)
	layout := esp32s3ELFLayout{
		iromFlashAddrSymbol: dataAddress,
		dromFlashAddrSymbol: dataAddress + 4,
	}
	elfData := []byte{0x10, 0x20, 0x30, 0x40, 0x50, 0x60, 0x70, 0x80, 0xaa}
	imageData := append([]byte(nil), elfData...)
	binary.LittleEndian.PutUint32(imageData[0:4], 0)
	binary.LittleEndian.PutUint32(imageData[4:8], 0x10000)
	if err := validateS3RAMSectionData(".data", dataAddress, elfData, imageData, layout, 0, 0x10000); err != nil {
		t.Fatalf("valid MMU page relocations rejected: %v", err)
	}

	changedOtherByte := append([]byte(nil), imageData...)
	changedOtherByte[8] ^= 1
	if err := validateS3RAMSectionData(".data", dataAddress, elfData, changedOtherByte, layout, 0, 0x10000); err == nil {
		t.Fatal("non-relocation .data difference was accepted")
	}

	wrongPageBase := append([]byte(nil), imageData...)
	binary.LittleEndian.PutUint32(wrongPageBase[4:8], 0x20000)
	if err := validateS3RAMSectionData(".data", dataAddress, elfData, wrongPageBase, layout, 0, 0x10000); err == nil {
		t.Fatal("incorrect DROM MMU page base was accepted")
	}

	if err := validateS3RAMSectionData(".iram", 0x40370000, elfData, imageData, layout, 0, 0x10000); err == nil {
		t.Fatal("flash relocation masking was incorrectly applied to .iram")
	}
}
