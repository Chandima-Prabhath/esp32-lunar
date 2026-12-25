package main

import (
	"bytes"
	"crypto/sha256"
	"debug/elf"
	"encoding/binary"
	"errors"
	"fmt"

	"esp32-wifi/internal/boardprofile"
)

const (
	esp32s3PageSize       = uint32(64 * 1024)
	esp32s3FlashWindowEnd = uint32(16 * 1024 * 1024)
	esp32s3IROMBase       = uint32(0x42000000)
	esp32s3IROMEnd        = uint32(0x44000000)
	esp32s3DROMBase       = uint32(0x3C000000)
	esp32s3DROMEnd        = uint32(0x3D000000)
)

type esp32s3ELFLayout struct {
	iromFlashAddrSymbol uint32
	dromFlashAddrSymbol uint32
	ramImageSize        uint32
	iromStart           uint32
	iromEnd             uint32
	dromStart           uint32
	dromEnd             uint32
	iromMMUPages        uint32
	dromMMUIndex        uint32
	dromMMUPages        uint32
	flashDataPhys       uint32
	flashDataPhysEnd    uint32
	flashDataStart      uint32
	flashDataEnd        uint32
	flashDataMMUIndex   uint32
	flashDataMMUPages   uint32
}

type espImageRAMSegment struct {
	address    uint32
	length     uint32
	dataOffset int
}

func loadESP32S3ELFLayout(path string, profile boardprofile.Profile) (esp32s3ELFLayout, error) {
	var layout esp32s3ELFLayout
	f, err := elf.Open(path)
	if err != nil {
		return layout, err
	}
	defer f.Close()

	symbols, err := f.Symbols()
	if err != nil {
		return layout, err
	}
	values := make(map[string]uint32, len(symbols))
	required := []string{
		"_irom_flash_addr", "_drom_flash_addr", "_ram_image_size",
		"_irom_start", "_irom_end", "_drom_start", "_drom_end",
		"_irom_mmu_pages", "_drom_mmu_index", "_drom_mmu_pages",
		"__flash_data_phys", "_flash_data_phys_end",
		"__flash_data_start", "__flash_data_end",
		"_flash_data_mmu_index", "_flash_data_mmu_pages",
	}
	for _, symbol := range symbols {
		for _, name := range required {
			if symbol.Name != name {
				continue
			}
			if symbol.Value > 0xFFFFFFFF {
				return layout, fmt.Errorf("ESP32-S3 ELF symbol %s exceeds 32-bit address space", name)
			}
			if _, exists := values[name]; exists {
				return layout, fmt.Errorf("ESP32-S3 ELF has duplicate symbol %s", name)
			}
			values[name] = uint32(symbol.Value)
		}
	}
	for _, name := range required {
		if _, ok := values[name]; !ok {
			return layout, fmt.Errorf("ESP32-S3 ELF is missing required symbol %s", name)
		}
	}
	layout = esp32s3ELFLayout{
		iromFlashAddrSymbol: values["_irom_flash_addr"],
		dromFlashAddrSymbol: values["_drom_flash_addr"],
		ramImageSize:        values["_ram_image_size"],
		iromStart:           values["_irom_start"],
		iromEnd:             values["_irom_end"],
		dromStart:           values["_drom_start"],
		dromEnd:             values["_drom_end"],
		iromMMUPages:        values["_irom_mmu_pages"],
		dromMMUIndex:        values["_drom_mmu_index"],
		dromMMUPages:        values["_drom_mmu_pages"],
		flashDataPhys:       values["__flash_data_phys"],
		flashDataPhysEnd:    values["_flash_data_phys_end"],
		flashDataStart:      values["__flash_data_start"],
		flashDataEnd:        values["__flash_data_end"],
		flashDataMMUIndex:   values["_flash_data_mmu_index"],
		flashDataMMUPages:   values["_flash_data_mmu_pages"],
	}
	if err := validateESP32S3ELFLayout(layout, profile); err != nil {
		return esp32s3ELFLayout{}, err
	}

	data := f.Section(".data")
	if data == nil || layout.iromFlashAddrSymbol < uint32(data.Addr) ||
		uint64(layout.iromFlashAddrSymbol)+4 > data.Addr+data.Size ||
		layout.dromFlashAddrSymbol < uint32(data.Addr) ||
		uint64(layout.dromFlashAddrSymbol)+4 > data.Addr+data.Size {
		return esp32s3ELFLayout{}, errors.New("ESP32-S3 flash-address variables are not both inside the ROM-loaded .data section")
	}
	return layout, nil
}

func validateESP32S3ELFLayout(layout esp32s3ELFLayout, profile boardprofile.Profile) error {
	if profile.Platform != "esp32s3" {
		return errors.New("ESP32-S3 ELF layout requires an ESP32-S3 board profile")
	}
	if layout.ramImageSize == 0 ||
		layout.iromStart < esp32s3IROMBase || layout.iromEnd <= layout.iromStart || layout.iromEnd > esp32s3IROMEnd ||
		layout.dromStart < esp32s3DROMBase || layout.dromEnd <= layout.dromStart || layout.dromEnd > esp32s3DROMEnd {
		return errors.New("ESP32-S3 ELF has invalid RAM-image, IROM, or DROM linker symbols")
	}
	page := uint64(esp32s3PageSize)
	iromPages := uint32((uint64(layout.iromEnd-esp32s3IROMBase) + page - 1) / page)
	dromIndex := (layout.dromStart - esp32s3DROMBase) / esp32s3PageSize
	if layout.iromMMUPages != iromPages || layout.dromMMUIndex != dromIndex ||
		layout.dromMMUIndex != layout.iromMMUPages {
		return errors.New("ESP32-S3 IROM/DROM MMU index relationship does not match linker addresses")
	}
	dromPages := uint32((uint64(layout.dromEnd-esp32s3DROMBase)+page-1)/page) - dromIndex
	if layout.dromMMUPages != dromPages {
		return errors.New("ESP32-S3 DROM MMU page count does not match linker range")
	}
	if uint64(layout.iromEnd-layout.iromStart) == 0 ||
		uint64(layout.dromEnd-layout.dromStart) == 0 {
		return errors.New("ESP32-S3 IROM and DROM must both contain payload")
	}

	expectedPhysEnd := uint64(profile.FlashDataOffsetBytes) + uint64(profile.FlashDataSizeBytes)
	if layout.flashDataPhys != profile.FlashDataOffsetBytes ||
		uint64(layout.flashDataPhysEnd) != expectedPhysEnd ||
		layout.flashDataPhys == 0 || layout.flashDataPhys%esp32s3PageSize != 0 ||
		layout.flashDataPhysEnd > esp32s3FlashWindowEnd ||
		layout.flashDataPhysEnd > profile.FlashCapacityBytes {
		return errors.New("ESP32-S3 ELF flash-data physical range does not match the board profile")
	}
	expectedFlashIndex := layout.dromMMUIndex + layout.dromMMUPages
	expectedFlashPages := uint32((expectedPhysEnd+page-1)/page) - layout.flashDataPhys/esp32s3PageSize
	if layout.flashDataMMUIndex != expectedFlashIndex ||
		layout.flashDataMMUPages != expectedFlashPages ||
		layout.flashDataMMUIndex+layout.flashDataMMUPages > 256 {
		return errors.New("ESP32-S3 machine.Flash MMU mapping is inconsistent or exceeds the lower 16 MiB flash window")
	}
	expectedStart := esp32s3DROMBase + layout.flashDataMMUIndex*esp32s3PageSize
	expectedEnd := expectedStart + (layout.flashDataPhysEnd - layout.flashDataPhys)
	if layout.flashDataStart != expectedStart || layout.flashDataEnd != expectedEnd {
		return errors.New("ESP32-S3 machine.Flash virtual bounds do not match its physical partition")
	}
	return nil
}

func parseESPImageRAM(image []byte) ([]espImageRAMSegment, int, int, error) {
	if len(image) < 24 || image[0] != 0xE9 {
		return nil, 0, 0, errors.New("not an ESP image")
	}
	segments := make([]espImageRAMSegment, 0, image[1])
	off := 24
	for i := 0; i < int(image[1]); i++ {
		if off+8 > len(image) {
			return nil, 0, 0, errors.New("truncated ESP image segment header")
		}
		address := binary.LittleEndian.Uint32(image[off : off+4])
		length := binary.LittleEndian.Uint32(image[off+4 : off+8])
		off += 8
		if uint64(off)+uint64(length) > uint64(len(image)) {
			return nil, 0, 0, errors.New("truncated ESP image segment payload")
		}
		segments = append(segments, espImageRAMSegment{
			address: address, length: length, dataOffset: off,
		})
		off += int(length)
	}
	hashOffset := (off + 16) &^ 15
	hashEnd := hashOffset + sha256.Size
	if hashOffset <= off || hashEnd > len(image) {
		return nil, 0, 0, errors.New("ESP image is missing its checksum or SHA-256")
	}
	return segments, hashOffset, hashEnd, nil
}

func verifyESPImageRAMIntegrity(image []byte, segments []espImageRAMSegment, hashOffset int) error {
	checksum := byte(0xEF)
	for _, segment := range segments {
		for _, value := range image[segment.dataOffset : segment.dataOffset+int(segment.length)] {
			checksum ^= value
		}
	}
	if image[hashOffset-1] != checksum {
		return errors.New("ESP image checksum is invalid before S3 relocation")
	}
	digest := sha256.Sum256(image[:hashOffset])
	if !bytes.Equal(image[hashOffset:hashOffset+sha256.Size], digest[:]) {
		return errors.New("ESP image SHA-256 is invalid before S3 relocation")
	}
	return nil
}

func offsetForESP32S3VMA(minOffset int, address uint32) int {
	offset := (minOffset &^ int(esp32s3PageSize-1)) + int(address&(esp32s3PageSize-1))
	if offset < minOffset {
		offset += int(esp32s3PageSize)
	}
	return offset
}

func s3ImageSegmentWord(image []byte, segments []espImageRAMSegment, address uint32) (uint32, error) {
	var value uint32
	matches := 0
	for _, segment := range segments {
		start := uint64(segment.address)
		end := start + uint64(segment.length)
		if uint64(address) >= start && uint64(address)+4 <= end {
			off := segment.dataOffset + int(uint64(address)-start)
			value = binary.LittleEndian.Uint32(image[off : off+4])
			matches++
		}
	}
	if matches != 1 {
		return 0, fmt.Errorf("expected one RAM image word at %#x, found %d", address, matches)
	}
	return value, nil
}

func patchS3ImageSegmentWord(image []byte, segments []espImageRAMSegment, address, value uint32) error {
	matches := 0
	for _, segment := range segments {
		start := uint64(segment.address)
		end := start + uint64(segment.length)
		if uint64(address) >= start && uint64(address)+4 <= end {
			off := segment.dataOffset + int(uint64(address)-start)
			binary.LittleEndian.PutUint32(image[off:off+4], value)
			matches++
		}
	}
	if matches != 1 {
		return fmt.Errorf("expected one RAM image word to patch at %#x, found %d", address, matches)
	}
	return nil
}

func relocateESP32S3(image []byte, layout esp32s3ELFLayout, profile boardprofile.Profile, slot, slotSize uint32) ([]byte, error) {
	if slot%esp32s3PageSize != 0 || slotSize == 0 || slotSize%esp32s3PageSize != 0 {
		return nil, errors.New("ESP32-S3 OTA slot base and size must be 64 KiB aligned")
	}
	slotEnd := uint64(slot) + uint64(slotSize)
	if slotEnd > uint64(profile.FlashCapacityBytes) ||
		slotEnd > uint64(layout.flashDataPhys) ||
		slotEnd > uint64(esp32s3FlashWindowEnd) {
		return nil, errors.New("ESP32-S3 OTA slot overlaps shared flash data or exceeds flash capacity")
	}

	segments, hashOffset, hashEnd, err := parseESPImageRAM(image)
	if err != nil {
		return nil, err
	}
	if uint32(hashEnd) != layout.ramImageSize {
		return nil, fmt.Errorf("ESP32-S3 RAM image size mismatch: ELF says %#x, binary is %#x", layout.ramImageSize, hashEnd)
	}
	if err := verifyESPImageRAMIntegrity(image, segments, hashOffset); err != nil {
		return nil, err
	}

	iromSize := int(layout.iromEnd - layout.iromStart)
	dromSize := int(layout.dromEnd - layout.dromStart)
	originalIROMOffset := offsetForESP32S3VMA(hashEnd, layout.iromStart)
	originalDROMOffset := offsetForESP32S3VMA(originalIROMOffset+iromSize, layout.dromStart)
	if originalIROMOffset != hashEnd ||
		originalDROMOffset-originalIROMOffset-iromSize >= 16 ||
		originalDROMOffset+dromSize != len(image) {
		return nil, errors.New("TinyGo ESP32-S3 binary flash payload layout does not match its ELF linker symbols")
	}
	iromData := append([]byte(nil), image[originalIROMOffset:originalIROMOffset+iromSize]...)
	dromData := append([]byte(nil), image[originalDROMOffset:originalDROMOffset+dromSize]...)

	oldIROMFlashAddr, err := s3ImageSegmentWord(image, segments, layout.iromFlashAddrSymbol)
	if err != nil {
		return nil, err
	}
	oldDROMFlashAddr, err := s3ImageSegmentWord(image, segments, layout.dromFlashAddrSymbol)
	if err != nil {
		return nil, err
	}
	if oldIROMFlashAddr != uint32(originalIROMOffset)&^(esp32s3PageSize-1) ||
		oldDROMFlashAddr != uint32(originalDROMOffset)&^(esp32s3PageSize-1) {
		return nil, errors.New("TinyGo ESP32-S3 flash-address variables do not match the standalone binary layout")
	}

	// Descriptor insertion adds 128 bytes after the 24-byte ESP header. The
	// final RAM image therefore grows by 128 bytes before IROM/DROM placement.
	finalRAMEnd := hashEnd + 128
	finalIROMOffset := offsetForESP32S3VMA(finalRAMEnd, layout.iromStart)
	finalDROMOffset := offsetForESP32S3VMA(finalIROMOffset+iromSize, layout.dromStart)
	preDescriptorIROM := finalIROMOffset - 128
	preDescriptorDROM := finalDROMOffset - 128
	if preDescriptorIROM < hashEnd ||
		preDescriptorDROM < preDescriptorIROM+iromSize ||
		finalDROMOffset+dromSize > int(slotSize) {
		return nil, errors.New("ESP32-S3 relocated IROM/DROM layout does not fit the OTA slot")
	}
	newIROMFlashAddr := slot + (uint32(finalIROMOffset) &^ (esp32s3PageSize - 1))
	newDROMFlashAddr := slot + (uint32(finalDROMOffset) &^ (esp32s3PageSize - 1))
	if uint64(newIROMFlashAddr) < uint64(slot) ||
		uint64(newDROMFlashAddr) < uint64(slot) ||
		uint64(newIROMFlashAddr) >= slotEnd ||
		uint64(newDROMFlashAddr) >= slotEnd {
		return nil, errors.New("ESP32-S3 relocated MMU page base is outside the OTA slot")
	}

	out := append([]byte(nil), image[:hashEnd]...)
	if err := patchS3ImageSegmentWord(out, segments, layout.iromFlashAddrSymbol, newIROMFlashAddr); err != nil {
		return nil, err
	}
	if err := patchS3ImageSegmentWord(out, segments, layout.dromFlashAddrSymbol, newDROMFlashAddr); err != nil {
		return nil, err
	}
	checksum := byte(0xEF)
	for _, segment := range segments {
		for _, value := range out[segment.dataOffset : segment.dataOffset+int(segment.length)] {
			checksum ^= value
		}
	}
	out[hashOffset-1] = checksum
	digest := sha256.Sum256(out[:hashOffset])
	copy(out[hashOffset:hashEnd], digest[:])

	out = append(out, make([]byte, preDescriptorIROM-len(out))...)
	out = append(out, iromData...)
	out = append(out, make([]byte, preDescriptorDROM-len(out))...)
	out = append(out, dromData...)
	if uint64(len(out))+128 > uint64(slotSize) {
		return nil, fmt.Errorf("ESP32-S3 image plus descriptor exceeds slot capacity %d", slotSize)
	}
	return out, nil
}

func validateESP32S3ELFImage(elfPath string, image []byte, layout esp32s3ELFLayout) error {
	f, err := elf.Open(elfPath)
	if err != nil {
		return err
	}
	defer f.Close()

	segments, hashOffset, hashEnd, err := parseESPImageRAM(image)
	if err != nil {
		return err
	}
	if uint32(hashEnd) != layout.ramImageSize {
		return errors.New("ESP32-S3 ELF RAM image size does not match emitted binary")
	}
	if err := verifyESPImageRAMIntegrity(image, segments, hashOffset); err != nil {
		return err
	}

	iromSize := int(layout.iromEnd - layout.iromStart)
	dromSize := int(layout.dromEnd - layout.dromStart)
	iromOffset := offsetForESP32S3VMA(hashEnd, layout.iromStart)
	dromOffset := offsetForESP32S3VMA(iromOffset+iromSize, layout.dromStart)
	if iromOffset != hashEnd || dromOffset-iromOffset-iromSize >= 16 ||
		dromOffset+dromSize != len(image) {
		return errors.New("ESP32-S3 binary payload offsets do not match the ELF layout")
	}

	checkSection := func(name string, address uint32, size int, binaryOffset int) error {
		section := f.Section(name)
		if section == nil {
			return fmt.Errorf("ESP32-S3 ELF is missing section %s", name)
		}
		data, err := section.Data()
		if err != nil {
			return err
		}
		if uint32(section.Addr) != address || len(data) != size ||
			!bytes.Equal(data, image[binaryOffset:binaryOffset+size]) {
			return fmt.Errorf("ESP32-S3 binary section %s does not match the supplied ELF", name)
		}
		return nil
	}
	if err := checkSection(".text", layout.iromStart, iromSize, iromOffset); err != nil {
		return err
	}
	if err := checkSection(".rodata", layout.dromStart, dromSize, dromOffset); err != nil {
		return err
	}
	iromPageBase := uint32(iromOffset) &^ (esp32s3PageSize - 1)
	dromPageBase := uint32(dromOffset) &^ (esp32s3PageSize - 1)
	for _, name := range []string{".data", ".iram"} {
		section := f.Section(name)
		if section == nil {
			return fmt.Errorf("ESP32-S3 ELF is missing section %s", name)
		}
		data, err := section.Data()
		if err != nil {
			return err
		}
		matches := 0
		for _, segment := range segments {
			if segment.address != uint32(section.Addr) || int(segment.length) != len(data) {
				continue
			}
			binaryData := image[segment.dataOffset : segment.dataOffset+int(segment.length)]
			if err := validateS3RAMSectionData(
				name, uint32(section.Addr), data, binaryData, layout,
				iromPageBase, dromPageBase,
			); err != nil {
				return err
			}
			matches++
		}
		if matches != 1 {
			return fmt.Errorf("expected one ESP32-S3 RAM image segment for ELF section %s, found %d", name, matches)
		}
	}
	return nil
}

// validateS3RAMSectionData checks the ROM-loaded RAM sections. TinyGo's ESP
// image writer fills the two .data flash-address variables with the standalone
// image's MMU page bases; those two words are the only permitted differences
// from the ELF section bytes.
func validateS3RAMSectionData(
	name string,
	sectionAddress uint32,
	elfData, imageData []byte,
	layout esp32s3ELFLayout,
	iromPageBase, dromPageBase uint32,
) error {
	if len(elfData) != len(imageData) {
		return fmt.Errorf("ESP32-S3 binary RAM section %s size differs from ELF", name)
	}
	expected := elfData
	if name == ".data" {
		expected = append([]byte(nil), elfData...)
		for _, relocation := range []struct {
			address uint32
			value   uint32
			name    string
		}{
			{layout.iromFlashAddrSymbol, iromPageBase, "_irom_flash_addr"},
			{layout.dromFlashAddrSymbol, dromPageBase, "_drom_flash_addr"},
		} {
			if relocation.address < sectionAddress {
				return fmt.Errorf("%s precedes the ELF .data section", relocation.name)
			}
			offset := uint64(relocation.address - sectionAddress)
			if offset+4 > uint64(len(imageData)) {
				return fmt.Errorf("%s is outside the ESP32-S3 image .data segment", relocation.name)
			}
			actual := binary.LittleEndian.Uint32(imageData[int(offset) : int(offset)+4])
			if actual != relocation.value {
				return fmt.Errorf(
					"%s MMU page base mismatch: image contains %#x, want %#x",
					relocation.name, actual, relocation.value,
				)
			}
			copy(expected[int(offset):int(offset)+4], imageData[int(offset):int(offset)+4])
		}
	} else if name != ".iram" {
		return fmt.Errorf("unsupported ESP32-S3 RAM section %s", name)
	}
	if !bytes.Equal(expected, imageData) {
		return fmt.Errorf("ESP32-S3 binary RAM section %s differs from ELF outside flash relocations", name)
	}
	return nil
}
	return nil
}
