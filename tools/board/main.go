// Command board discovers ESP32 silicon and attached SPI flash using esptool.
// It is deliberately read-only: it never reads the MAC address explicitly,
// reads flash contents, writes flash, or changes eFuses.
package main

import (
	"context"
	"encoding/json"
	"errors"
	"flag"
	"fmt"
	"io"
	"os"
	"os/exec"
	"path/filepath"
	"regexp"
	"strconv"
	"strings"
	"time"
)

const reportSchemaVersion = 1

type DiscoveryReport struct {
	SchemaVersion int       `json:"schema_version"`
	DiscoveredAt  time.Time `json:"discovered_at"`
	Tool          ToolInfo  `json:"tool"`
	Method        string    `json:"method"`
	Device        Device    `json:"device"`
	Flash         Flash     `json:"flash"`
}

type ToolInfo struct {
	Name    string `json:"name"`
	Version string `json:"version"`
}

type Device struct {
	ChipVariant     string `json:"chip_variant"`
	SiliconRevision string `json:"silicon_revision"`
	CrystalMHz      int    `json:"crystal_mhz,omitempty"`
}

type Flash struct {
	ManufacturerID string `json:"manufacturer_id"`
	DeviceID       string `json:"device_id"`
	CapacityBytes  uint64 `json:"capacity_bytes"`
	Voltage        string `json:"voltage,omitempty"`
}

var (
	chipPattern         = regexp.MustCompile(`(?m)^Chip type:\s*([^\s]+)\s+\(revision\s+v?([0-9.]+)\)\s*$`)
	crystalPattern      = regexp.MustCompile(`(?m)^Crystal frequency:\s*([0-9]+)\s*MHz\s*$`)
	manufacturerPattern = regexp.MustCompile(`(?m)^Manufacturer:\s*([0-9a-fA-F]{1,2})\s*$`)
	devicePattern       = regexp.MustCompile(`(?m)^Device:\s*([0-9a-fA-F]{1,4})\s*$`)
	sizePattern         = regexp.MustCompile(`(?mi)^Detected flash size:\s*([0-9]+)\s*(MB|MiB|KB|KiB)\s*$`)
	voltagePattern      = regexp.MustCompile(`(?mi)^Flash voltage set by a strapping pin:\s*(1\.8V|3\.3V)\s*// Command board discovers ESP32 silicon and attached SPI flash using esptool.
// It is deliberately read-only: it never reads the MAC address explicitly,
// reads flash contents, writes flash, or changes eFuses.
package main

import (
	"context"
	"encoding/json"
	"errors"
	"flag"
	"fmt"
	"io"
	"os"
	"os/exec"
	"path/filepath"
	"regexp"
	"strconv"
	"strings"
	"time"
)

const reportSchemaVersion = 1

type DiscoveryReport struct {
	SchemaVersion int       `json:"schema_version"`
	DiscoveredAt  time.Time `json:"discovered_at"`
	Tool          ToolInfo  `json:"tool"`
	Method        string    `json:"method"`
	Device        Device    `json:"device"`
	Flash         Flash     `json:"flash"`
}

type ToolInfo struct {
	Name    string `json:"name"`
	Version string `json:"version"`
}

type Device struct {
	ChipVariant     string `json:"chip_variant"`
	SiliconRevision string `json:"silicon_revision"`
	CrystalMHz      int    `json:"crystal_mhz,omitempty"`
}

type Flash struct {
	ManufacturerID string `json:"manufacturer_id"`
	DeviceID       string `json:"device_id"`
	CapacityBytes  uint64 `json:"capacity_bytes"`
	Voltage        string `json:"voltage,omitempty"`
}

var (
	chipPattern         = regexp.MustCompile(`(?m)^Chip type:\s*([^\s]+)\s+\(revision\s+v?([0-9.]+)\)\s*$`)
	crystalPattern      = regexp.MustCompile(`(?m)^Crystal frequency:\s*([0-9]+)\s*MHz\s*$`)
	manufacturerPattern = regexp.MustCompile(`(?m)^Manufacturer:\s*([0-9a-fA-F]{1,2})\s*$`)
	devicePattern       = regexp.MustCompile(`(?m)^Device:\s*([0-9a-fA-F]{1,4})\s*$`)
	sizePattern         = regexp.MustCompile(`(?mi)^Detected flash size:\s*([0-9]+)\s*(MB|MiB|KB|KiB)\s*$`)
)
	versionPattern      = regexp.MustCompile(`(?m)^([0-9]+\.[0-9]+(?:\.[0-9]+)?)\s*// Command board discovers ESP32 silicon and attached SPI flash using esptool.
// It is deliberately read-only: it never reads the MAC address explicitly,
// reads flash contents, writes flash, or changes eFuses.
package main

import (
	"context"
	"encoding/json"
	"errors"
	"flag"
	"fmt"
	"io"
	"os"
	"os/exec"
	"path/filepath"
	"regexp"
	"strconv"
	"strings"
	"time"
)

const reportSchemaVersion = 1

type DiscoveryReport struct {
	SchemaVersion int       `json:"schema_version"`
	DiscoveredAt  time.Time `json:"discovered_at"`
	Tool          ToolInfo  `json:"tool"`
	Method        string    `json:"method"`
	Device        Device    `json:"device"`
	Flash         Flash     `json:"flash"`
}

type ToolInfo struct {
	Name    string `json:"name"`
	Version string `json:"version"`
}

type Device struct {
	ChipVariant     string `json:"chip_variant"`
	SiliconRevision string `json:"silicon_revision"`
	CrystalMHz      int    `json:"crystal_mhz,omitempty"`
}

type Flash struct {
	ManufacturerID string `json:"manufacturer_id"`
	DeviceID       string `json:"device_id"`
	CapacityBytes  uint64 `json:"capacity_bytes"`
	Voltage        string `json:"voltage,omitempty"`
}

var (
	chipPattern         = regexp.MustCompile(`(?m)^Chip type:\s*([^\s]+)\s+\(revision\s+v?([0-9.]+)\)\s*$`)
	crystalPattern      = regexp.MustCompile(`(?m)^Crystal frequency:\s*([0-9]+)\s*MHz\s*$`)
	manufacturerPattern = regexp.MustCompile(`(?m)^Manufacturer:\s*([0-9a-fA-F]{1,2})\s*$`)
	devicePattern       = regexp.MustCompile(`(?m)^Device:\s*([0-9a-fA-F]{1,4})\s*$`)
	sizePattern         = regexp.MustCompile(`(?mi)^Detected flash size:\s*([0-9]+)\s*(MB|MiB|KB|KiB)\s*$`)
)
)

func main() {
	if len(os.Args) < 2 {
		fatal(errors.New("usage: board discover|validate|import [flags]"))
	}
	var err error
	switch os.Args[1] {
	case "discover":
		err = discover(os.Args[2:])
	case "validate":
		err = validate(os.Args[2:])
	case "import":
		err = importProfiles(os.Args[2:])
	default:
		err = fmt.Errorf("unknown command %q", os.Args[1])
	}
	if err != nil {
		fatal(err)
	}
}

func fatal(err error) {
	fmt.Fprintln(os.Stderr, "board:", err)
	os.Exit(1)
}

func run(ctx context.Context, name string, args ...string) (string, error) {
	cmd := exec.CommandContext(ctx, name, args...)
	out, err := cmd.CombinedOutput()
	if err != nil {
		// Never echo raw esptool output: its connection banner contains the
		// factory MAC address. Parsed reports intentionally exclude it.
		return "", fmt.Errorf("%s %s failed: %w", name, strings.Join(args, " "), err)
	}
	return string(out), nil
}

func discover(args []string) error {
	fs := flag.NewFlagSet("discover", flag.ContinueOnError)
	port := fs.String("port", "", "serial port (required)")
	esptool := fs.String("esptool", "esptool", "esptool executable")
	outPath := fs.String("out", "hardware-report.json", "JSON report path")
	timeout := fs.Duration("timeout", 45*time.Second, "overall command timeout")
	if err := fs.Parse(args); err != nil {
		return err
	}
	if *port == "" {
		return errors.New("--port is required")
	}
	if *timeout <= 0 {
		return errors.New("--timeout must be positive")
	}

	ctx, cancel := context.WithTimeout(context.Background(), *timeout)
	defer cancel()
	versionText, err := run(ctx, *esptool, "version")
	if err != nil {
		return err
	}
	version := ""
	if match := versionPattern.FindStringSubmatch(versionText); len(match) == 2 {
		version = match[1]
	}
	if version == "" {
		return errors.New("esptool returned an empty version")
	}

	// --no-stub uses the ROM bootloader and avoids uploading a temporary
	// flasher. flash-id is read-only and does not inspect flash contents.
	output, err := run(ctx, *esptool, "--chip", "esp32", "--port", *port, "--no-stub", "flash-id")
	if err != nil {
		return err
	}
	report, err := parseFlashID(output)
	if err != nil {
		return err
	}
	report.SchemaVersion = reportSchemaVersion
	report.DiscoveredAt = time.Now().UTC()
	report.Tool = ToolInfo{Name: "esptool", Version: version}
	report.Method = "rom_bootloader_no_stub"

	data, err := json.MarshalIndent(report, "", "  ")
	if err != nil {
		return err
	}
	data = append(data, '\n')
	if err := os.MkdirAll(filepath.Dir(*outPath), 0o755); err != nil {
		return err
	}
	if err := os.WriteFile(*outPath, data, 0o600); err != nil {
		return err
	}
	fmt.Printf("Discovery report written to %s\n", *outPath)
	fmt.Printf("Detected %s rev %s, flash %d bytes (%s / %s)\n",
		report.Device.ChipVariant, report.Device.SiliconRevision,
		report.Flash.CapacityBytes, report.Flash.ManufacturerID, report.Flash.DeviceID)
	return nil
}

func parseFlashID(output string) (DiscoveryReport, error) {
	var r DiscoveryReport
	chip := chipPattern.FindStringSubmatch(output)
	if len(chip) != 3 {
		return r, errors.New("could not parse chip variant/revision from esptool output")
	}
	r.Device.ChipVariant, r.Device.SiliconRevision = chip[1], chip[2]
	if m := crystalPattern.FindStringSubmatch(output); len(m) == 2 {
		r.Device.CrystalMHz, _ = strconv.Atoi(m[1])
	}
	manufacturer := manufacturerPattern.FindStringSubmatch(output)
	device := devicePattern.FindStringSubmatch(output)
	size := sizePattern.FindStringSubmatch(output)
	if len(manufacturer) != 2 || len(device) != 2 || len(size) != 3 {
		return r, errors.New("flash identification incomplete; refusing to create a partial hardware report")
	}
	r.Flash.ManufacturerID = "0x" + strings.ToLower(manufacturer[1])
	r.Flash.DeviceID = "0x" + strings.ToLower(device[1])
	n, _ := strconv.ParseUint(size[1], 10, 64)
	switch strings.ToLower(size[2]) {
	case "mb", "mib":
		r.Flash.CapacityBytes = n * 1024 * 1024
	case "kb", "kib":
		r.Flash.CapacityBytes = n * 1024
	}
	if r.Flash.CapacityBytes == 0 {
		return r, errors.New("invalid flash capacity")
	}
	if m := voltagePattern.FindStringSubmatch(output); len(m) == 2 {
		r.Flash.Voltage = m[1]
	}
	return r, nil
}

func readReport(path string) (DiscoveryReport, error) {
	var r DiscoveryReport
	data, err := os.ReadFile(path)
	if err != nil {
		return r, err
	}
	dec := json.NewDecoder(strings.NewReader(string(data)))
	dec.DisallowUnknownFields()
	if err := dec.Decode(&r); err != nil {
		return r, fmt.Errorf("invalid discovery report: %w", err)
	}
	var trailing any
	if err := dec.Decode(&trailing); err != io.EOF {
		if err == nil {
			return r, errors.New("discovery report contains multiple JSON values")
		}
		return r, fmt.Errorf("invalid trailing data in discovery report: %w", err)
	}
	if r.SchemaVersion != reportSchemaVersion {
		return r, fmt.Errorf("unsupported report schema %d", r.SchemaVersion)
	}
	if r.Device.ChipVariant == "" || r.Device.SiliconRevision == "" ||
		r.Flash.ManufacturerID == "" || r.Flash.DeviceID == "" || r.Flash.CapacityBytes == 0 {
		return r, errors.New("report is incomplete")
	}
	return r, nil
}

func validate(args []string) error {
	fs := flag.NewFlagSet("validate", flag.ContinueOnError)
	reportPath := fs.String("report", "", "discovery JSON report")
	expectedChip := fs.String("expected-chip", "", "require this exact MCU variant")
	minFlash := fs.Uint64("min-flash-bytes", 0, "minimum required SPI flash capacity")
	if err := fs.Parse(args); err != nil {
		return err
	}
	if *reportPath == "" {
		return errors.New("--report is required")
	}
	r, err := readReport(*reportPath)
	if err != nil {
		return err
	}
	if *expectedChip != "" && r.Device.ChipVariant != *expectedChip {
		return fmt.Errorf("MCU mismatch: detected %s, expected %s", r.Device.ChipVariant, *expectedChip)
	}
	if *minFlash > 0 && r.Flash.CapacityBytes < *minFlash {
		return fmt.Errorf("insufficient flash: detected %d bytes, need at least %d", r.Flash.CapacityBytes, *minFlash)
	}
	fmt.Println("Discovery report is valid.")
	return nil
}

func validSlug(value string) bool {
	return regexp.MustCompile(`^[a-z0-9]+(?:-[a-z0-9]+)*$`).MatchString(value)
}

func importProfiles(args []string) error {
	fs := flag.NewFlagSet("import", flag.ContinueOnError)
	reportPath := fs.String("report", "", "discovery JSON report")
	boardID := fs.String("board-id", "", "candidate board profile ID")
	boardFamily := fs.String("board-family", "unknown", "physical board family")
	pins := fs.Int("connector-pins", 0, "number of connector pins, if known")
	target := fs.String("tinygo-target", "", "TinyGo target (optional)")
	layout := fs.String("flash-layout-id", "", "known firmware flash layout ID (optional)")
	abi := fs.Uint("bootloader-abi", 0, "known bootloader ABI (optional)")
	outDir := fs.String("out-dir", "build/board-import", "candidate output directory")
	if err := fs.Parse(args); err != nil {
		return err
	}
	if *reportPath == "" || *boardID == "" {
		return errors.New("--report and --board-id are required")
	}
	if !validSlug(*boardID) {
		return errors.New("--board-id must be a lowercase kebab-case identifier")
	}
	for name, value := range map[string]string{"--board-family": *boardFamily, "--tinygo-target": *target, "--flash-layout-id": *layout} {
		if value != "" && value != "unknown" && !validSlug(value) {
			return fmt.Errorf("%s must be a lowercase kebab-case identifier", name)
		}
	}
	if *pins < 0 {
		return errors.New("--connector-pins cannot be negative")
	}
	r, err := readReport(*reportPath)
	if err != nil {
		return err
	}
	mcuID := strings.ToLower(strings.ReplaceAll(r.Device.ChipVariant, "_", "-"))
	mcuID = strings.ReplaceAll(mcuID, " ", "-")
	if !validSlug(mcuID) {
		return fmt.Errorf("unsupported MCU identifier %q from esptool", r.Device.ChipVariant)
	}
	mcuDir := filepath.Join(*outDir, "mcu")
	boardDir := filepath.Join(*outDir, "boards", *boardID)
	if err := os.MkdirAll(mcuDir, 0o755); err != nil {
		return err
	}
	if err := os.MkdirAll(boardDir, 0o755); err != nil {
		return err
	}

	crystalMHz := "unknown"
	crystalConfidence := "unknown"
	if r.Device.CrystalMHz > 0 {
		crystalMHz = strconv.Itoa(r.Device.CrystalMHz)
		crystalConfidence = "observed_by_esptool"
	}
	mcuYAML := fmt.Sprintf(`schema_version: 1
profile:
  id: %s
  status: candidate
  generated_from_report_schema: %d
mcu:
  family: %s
  variant: %s
  silicon_revision: "%s"
`, mcuID, r.SchemaVersion, strings.Split(mcuID, "-")[0], r.Device.ChipVariant, r.Device.SiliconRevision)
	boardYAML := fmt.Sprintf(`schema_version: 1
profile:
  id: %s
  status: candidate
  generated_from_report: %q
product:
  id: moonlamp
board:
  family: %s
  connector_pin_count: %d
  vendor: unknown
  model: unknown
  pcb_revision: unknown
  schematic_verified: false
mcu_profile: ../../mcu/%s.yaml
module:
  crystal_frequency_mhz: %s
  crystal_confidence: %s
flash:
  manufacturer_id: "%s"
  device_id: "%s"
  capacity_bytes: %d
  voltage: "%s"
firmware:
  tinygo_target: "%s"
  flash_layout_id: "%s"
  bootloader_abi: %d
unverified:
  - gpio_mapping
  - onboard_led_pin_and_polarity
  - usb_uart_bridge
  - voltage_regulator
  - power_input_limits
`, *boardID, filepath.Base(*reportPath), *boardFamily, *pins, mcuID,
		crystalMHz, crystalConfidence, r.Flash.ManufacturerID, r.Flash.DeviceID,
		r.Flash.CapacityBytes, r.Flash.Voltage, *target, *layout, *abi)

	mcuPath := filepath.Join(mcuDir, mcuID+".yaml")
	boardPath := filepath.Join(boardDir, "board.yaml")
	for _, path := range []string{mcuPath, boardPath} {
		if _, err := os.Stat(path); err == nil {
			return fmt.Errorf("refusing to overwrite %s", path)
		}
	}
	if err := os.WriteFile(mcuPath, []byte(mcuYAML), 0o644); err != nil {
		return err
	}
	if err := os.WriteFile(boardPath, []byte(boardYAML), 0o644); err != nil {
		_ = os.Remove(mcuPath)
		return err
	}
	fmt.Printf("Candidate profiles generated under %s\nReview them before committing or using them for firmware builds.\n", *outDir)
	return nil
}
