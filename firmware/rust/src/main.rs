#![no_std]
#![feature(asm_experimental_arch)]
#![no_main]

use core::{cell::RefCell, str};

use embassy_executor::Spawner;
use lunar_core::ConfigStore;
use esp_hal::{
    Blocking,
    flash::{Config as FlashConfig, Flash},
    ram,
    uart::{Config as UartConfig, Uart},
};
use static_cell::StaticCell;

#[macro_use]
mod platform;
mod control;
mod storage;

#[cfg(all(feature = "chip-esp32", feature = "chip-esp32s3"))]
compile_error!("select exactly one chip feature");
#[cfg(not(any(feature = "chip-esp32", feature = "chip-esp32s3")))]
compile_error!("select exactly one chip feature: chip-esp32 or chip-esp32s3");
#[cfg(all(feature = "ota-rollback-test-factory", feature = "ota-rollback-test-candidate"))]
compile_error!("select only one OTA rollback test image role");
#[cfg(any(
    all(feature = "ota-confirm-test-candidate", feature = "ota-rollback-test-factory"),
    all(feature = "ota-confirm-test-candidate", feature = "ota-rollback-test-candidate")
))]
compile_error!("OTA confirmation test image must be built separately from rollback test roles");

#[cfg(feature = "chip-esp32")]
const TARGET_LABEL: &str = "ESP32";
#[cfg(feature = "chip-esp32s3")]
const TARGET_LABEL: &str = "ESP32-S3";

include!(concat!(env!("OUT_DIR"), "/ota_build_identity.rs"));

esp_bootloader_esp_idf::esp_app_desc!(
    env!("LUNAR_FIRMWARE_VERSION_STR"),
    env!("CARGO_PKG_NAME"),
    esp_bootloader_esp_idf::BUILD_TIME,
    esp_bootloader_esp_idf::BUILD_DATE,
    esp_bootloader_esp_idf::ESP_IDF_COMPATIBLE_VERSION,
    esp_bootloader_esp_idf::MMU_PAGE_SIZE,
    0,
    u16::MAX,
    LUNAR_SECURITY_VERSION
);

static FLASH: StaticCell<storage::SharedFlash> = StaticCell::new();
static CONFIG_STORE: StaticCell<storage::FlashConfigStore<'static>> = StaticCell::new();

#[cfg(feature = "chip-esp32")]
#[embassy_executor::task]
async fn ota_button_task(
    stack: embassy_net::Stack<'static>,
    flash: &'static storage::SharedFlash,
    mut button: esp_hal::gpio::Input<'static>,
) {
    use embassy_time::{Duration, Timer};
    use lunar_core::update::UpdateChannel;

    // This buffer is separate from the configuration store buffer because
    // both services can be active concurrently. It is claimed once and reused.
    let table_buffer = storage::ota_partition_table_buffer();
    loop {
        if button.is_low() {
            Timer::after(Duration::from_secs(3)).await;
            if button.is_low() {
                crate::log_info_auto!("main", "Development OTA requested. Fetching signed release from GitHub...");
                match platform::ota::check_and_install(
                    stack,
                    flash,
                    table_buffer,
                    UpdateChannel::Development,
                ).await {
                    Ok(()) => {
                        crate::log_info_auto!("main", "OTA image activated; waiting for BOOT release before reboot.");
                        // GPIO0 must be high at reset or the ROM enters download mode.
                        while button.is_low() {
                            Timer::after(Duration::from_millis(100)).await;
                        }
                        crate::log_info_auto!("main", "Rebooting into the candidate slot.");
                        // Let the UART record drain before the software reset.
                        Timer::after(Duration::from_millis(250)).await;
                        esp_hal::system::software_reset();
                    }
                    Err(error) => crate::log_error_auto!("main", "OTA check/install failed: {error:?}"),
                }
                // Require a release before another attempt so one long press
                // cannot repeatedly start downloads or rewrite OTA metadata.
                while button.is_low() {
                    Timer::after(Duration::from_millis(100)).await;
                }
            }
        }
        Timer::after(Duration::from_millis(100)).await;
    }
}

#[cfg(all(feature = "chip-esp32", feature = "ota-network-emulator-test"))]
#[embassy_executor::task]
async fn ota_network_emulator_test_task(
    stack: embassy_net::Stack<'static>,
    flash: &'static storage::SharedFlash,
) {
    use embassy_time::{Duration, Timer};
    use lunar_core::update::UpdateChannel;

    // Run the same OTA entry point used by the physical BOOT-button task,
    // but only after the emulated Wi-Fi station has obtained IPv4 via DHCP.
    let mut connected = false;
    for _ in 0..30 {
        if stack.is_link_up() && stack.config_v4().is_some() {
            connected = true;
            break;
        }
        Timer::after(Duration::from_secs(1)).await;
    }
    if !connected {
        esp_println::println!("OTA_EMULATOR_TEST: RESULT=FAIL: Wi-Fi did not obtain an IPv4 lease");
        loop {
            Timer::after(Duration::from_secs(60)).await;
        }
    }

    esp_println::println!("OTA_EMULATOR_TEST: Wi-Fi ready; running production OTA check/install path.");
    let table_buffer = storage::ota_partition_table_buffer();
    match platform::ota::check_and_install(
        stack,
        flash,
        table_buffer,
        UpdateChannel::Development,
    ).await {
        Ok(()) => {
            esp_println::println!("OTA_EMULATOR_TEST: RESULT=PASS (GitHub HTTPS, signed manifest, streamed image, flash validation and OTA activation)");
            loop {
                Timer::after(Duration::from_secs(60)).await;
            }
        }
        Err(error) => {
            esp_println::println!("OTA_EMULATOR_TEST: RESULT=FAIL: {error:?}");
            loop {
                Timer::after(Duration::from_secs(60)).await;
            }
        },
    }
}

#[inline(always)]
fn idle_until_interrupt() {
    unsafe {
        core::arch::asm!("waiti 0");
    }
}

#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    esp_println::println!("[PANIC] {info}");
    loop {
        idle_until_interrupt();
    }
}

fn report_heap(stage: &str) {
    let stats = esp_alloc::HEAP.stats();
    crate::log_debug_auto!("main", 
        "HEAP {stage}: size={} used={} free={} max_used={}",
        stats.size,
        stats.current_usage,
        stats.size.saturating_sub(stats.current_usage),
        stats.max_usage
    );
}

/// Clear a bounded credential buffer with volatile writes so optimization
/// cannot remove the wipe as an otherwise-unused store.
#[inline(never)]
fn clear_buffer(buffer: &mut [u8]) {
    for byte in buffer.iter_mut() {
        unsafe {
            core::ptr::write_volatile(byte, 0);
        }
    }
}

/// Read one bounded line from the USB-UART serial console without echoing it.
/// Leading CR/LF bytes are ignored so CRLF terminals work across prompts.
fn read_serial_line(
    uart: &mut Uart<'_, Blocking>,
    prompt: &str,
    buffer: &mut [u8],
) -> usize {
    crate::log_info_auto!("main", "{prompt}");
    let mut length = 0usize;
    let mut overflow = false;

    loop {
        let mut byte = [0u8; 1];
        uart.read(&mut byte)
            .unwrap_or_else(|error| panic!("Serial input failed: {error:?}"));

        match byte[0] {
            b'\r' | b'\n' => {
                if length == 0 {
                    continue;
                }
                if overflow {
                    panic!("Input exceeded the maximum allowed length");
                }
                return length;
            }
            8 | 127 => {
                if length > 0 {
                    length -= 1;
                    buffer[length] = 0;
                }
            }
            value => {
                if length < buffer.len() {
                    buffer[length] = value;
                    length += 1;
                } else {
                    overflow = true;
                }
            }
        }
    }
}

#[esp_rtos::main]
async fn main(spawner: Spawner) -> ! {
    let config = platform::board::hal_config();
    let peripherals = esp_hal::init(config);

    // Console routing is a board-profile decision, not a chip-family default.
    #[cfg(feature = "chip-esp32")]
    let mut serial = platform::board::configure_console(peripherals.UART1, peripherals.GPIO3);
    #[cfg(feature = "chip-esp32s3")]
    let mut serial = platform::board::configure_console(peripherals.UART1);

    // Wi-Fi's driver and scheduler require dynamic memory. Reclaim the
    // dedicated uninitialized RAM region and add a second bounded heap.
    esp_alloc::heap_allocator!(#[ram(reclaimed)] size: 64 * 1024);
    esp_alloc::heap_allocator!(size: 36 * 1024);

    crate::log_info_auto!("main", "ESP32 Lunar Rust experiment");
    crate::log_info_auto!("main", "Target: {TARGET_LABEL} (selected by an explicit build feature)");
    // The factory rollback marker is emitted only after orphan OTA metadata is
    // cleared and verified below.
    #[cfg(feature = "ota-rollback-test-candidate")]
    crate::log_info_auto!("main", "OTA_ROLLBACK_TEST: CANDIDATE");
    crate::log_info_auto!("main", "Board profile: {}", platform::board::PROFILE_ID);
    crate::log_info_auto!("main", "Portability foundation: portable core with chip-specific platform adapters");
    crate::log_info_auto!("main", "eFuse policy: physical irreversible burns are DISABLED by default");
    #[cfg(feature = "efuse-emulator-model")]
    {
        use lunar_core::security::EfuseSecureVersionModel;
        let mut model = EfuseSecureVersionModel::new();
        model.advance_to(2).unwrap_or_else(|_| panic!("eFuse emulator model could not advance"));
        if model.allows_image(1) || !model.allows_image(2) {
            panic!("eFuse emulator model failed downgrade policy check");
        }
        model.advance_to(3).unwrap_or_else(|_| panic!("eFuse emulator model could not advance"));
        if model.allows_image(2) || !model.allows_image(3) || model.secure_version() != 3 {
            panic!("eFuse emulator model failed monotonicity check");
        }
        crate::log_info_auto!("main", "EFUSE_EMULATOR_MODEL: PASS (software-only; no hardware eFuse access)");
    }
    crate::log_info_auto!("main", "CPU clock: 80 MHz");
    report_heap("after allocator initialization");

    let flash = FLASH.init(embassy_sync::blocking_mutex::Mutex::new(RefCell::new(
        Flash::new(peripherals.FLASH, FlashConfig::default())
            .unwrap_or_else(|error| panic!("Flash initialization failed: {error:?}")),
    )));
    let partition_table_buffer = storage::partition_table_buffer();
    let store = CONFIG_STORE.init(
        storage::FlashConfigStore::new(flash, partition_table_buffer)
            .unwrap_or_else(|_| panic!("Cannot initialize the validated settings flash region"))
    );
    store.validate_partition_layout()
        .unwrap_or_else(|_| panic!("Runtime partition table does not match the selected board profile; persistent writes are disabled"));

    // A factory boot after invalid OTA-data records must recover safely.
    // CI corrupts one or both OTA selection records in the actual flash image.
    #[cfg(feature = "ota-platform-corrupt-test")]
    {
        use lunar_core::ota::OtaSlot;
        let adapter = platform::ota::FlashOtaAdapter::new(
            flash,
            storage::ota_partition_table_buffer(),
        ).unwrap_or_else(|error| panic!("OTA-data reconciliation failed: {error:?}"));
        let expected_target = match adapter.booted_slot() {
            None | Some(OtaSlot::B) => OtaSlot::A,
            Some(OtaSlot::A) => OtaSlot::B,
        };
        if adapter.target_slot() != expected_target {
            panic!("OTA-data reconciliation selected the running slot as its target");
        }
        crate::log_info_auto!("main", "OTA_PLATFORM_CORRUPT_TEST: PASS (OTA-data reconciled to running app; inactive slot selected)");
        loop { core::future::pending::<()>().await; }
    }

    // Exercise the real ESP-IDF OTA adapter against a factory-booted flash.
    // This covers the exact platform path that portable transaction tests cannot.
    #[cfg(feature = "ota-platform-factory-test")]
    {
        use lunar_core::ota::{OtaFlash, OtaSlot};
        let mut adapter = platform::ota::FlashOtaAdapter::new(
            flash,
            storage::ota_partition_table_buffer(),
        ).unwrap_or_else(|error| panic!("Factory OTA adapter initialization failed: {error:?}"));
        if adapter.booted_slot() != None {
            panic!("Factory OTA test did not detect the factory app as the running partition");
        }
        if adapter.target_slot() != OtaSlot::A || adapter.slot_capacity() != 0x120000 {
            panic!("Factory OTA adapter selected an unexpected target partition");
        }
        adapter.erase(OtaSlot::A, 4096)
            .unwrap_or_else(|error| panic!("Factory OTA test erase failed: {error:?}"));
        let pattern = [0xA5u8; 16];
        adapter.write(OtaSlot::A, 0, &pattern)
            .unwrap_or_else(|error| panic!("Factory OTA test write failed: {error:?}"));
        let mut readback = [0u8; 16];
        adapter.read(OtaSlot::A, 0, &mut readback)
            .unwrap_or_else(|error| panic!("Factory OTA test read failed: {error:?}"));
        if readback != pattern {
            panic!("Factory OTA test flash readback mismatch");
        }
        crate::log_info_auto!("main", "OTA_PLATFORM_FACTORY_TEST: PASS (factory detected, ota_0 selected, erase/write/read verified)");
        loop { core::future::pending::<()>().await; }
    }

    #[cfg(feature = "ota-rollback-test-factory")]
    {
        let confirmed = store.confirm_pending_ota()
            .unwrap_or_else(|_| panic!("Factory rollback could not reconcile OTA journal"));
        if confirmed {
            panic!("Factory boot must never confirm an OTA candidate");
        }
        let state = store.load_ota_version_state()
            .unwrap_or_else(|_| panic!("Factory rollback could not read OTA journal"))
            .unwrap_or_else(|| panic!("Factory rollback lost the OTA journal"));
        if state.pending().is_some() {
            panic!("Factory rollback left orphan pending OTA metadata");
        }
        crate::log_info_auto!("main", "OTA_ROLLBACK_TEST: FACTORY");
        loop {
            core::future::pending::<()>().await;
        }
    }

    #[cfg(feature = "ota-state-seed-test")]
    {
        let running_version = crate::ESP_APP_DESC.version().parse::<u32>()
            .unwrap_or_else(|_| panic!("OTA seed test descriptor version is invalid"));
        let running_security = crate::ESP_APP_DESC.secure_version();
        match store.load_ota_version_state()
            .unwrap_or_else(|_| panic!("OTA seed test could not read OTA journal"))
        {
            None => {
                let seeded = lunar_core::ota::OtaVersionState::from_running_image(
                    running_version, running_security,
                ).unwrap_or_else(|_| panic!("OTA seed test rejected running image identity"));
                store.seed_ota_version_state(&seeded)
                    .unwrap_or_else(|_| panic!("OTA seed test could not persist running floor"));
                let readback = store.load_ota_version_state()
                    .unwrap_or_else(|_| panic!("OTA seed test could not read back floor"))
                    .unwrap_or_else(|| panic!("OTA seed test did not persist floor"));
                if readback != seeded {
                    panic!("OTA seed test readback mismatch");
                }
                crate::log_info_auto!("main", "OTA_STATE_SEED_TEST: SEEDED");
            }
            Some(state) => {
                if state.confirmed_firmware_version() != running_version
                    || state.confirmed_security_version() != running_security
                    || state.pending().is_some()
                {
                    panic!("OTA seed test persisted floor does not match running image");
                }
                crate::log_info_auto!("main", "OTA_STATE_SEED_TEST: PERSISTED");
            }
        }
        loop {
            core::future::pending::<()>().await;
        }
    }

    // Never allow a firmware built for another package, silicon revision or
    // flash density to proceed into network setup or OTA.
    #[cfg(all(
        feature = "chip-esp32",
        not(feature = "ci-emulator"),
        not(any(
            feature = "ota-rollback-test-factory",
            feature = "ota-rollback-test-candidate",
            feature = "ota-confirm-test-candidate"
        ))
    ))]
    {
        let flash_bytes = store.flash_capacity();
        let chip_type = esp_hal::efuse::chip_type();
        let revision = esp_hal::efuse::chip_revision();
        let flash_jedec_id = store.flash_jedec_id();
        crate::log_info_auto!("main", 
            "Detected ESP32 package={chip_type:?} revision={}.{} JEDEC-ID={:#08x} flash={} bytes",
            revision.major,
            revision.minor,
            flash_jedec_id,
            flash_bytes
        );
        let identity = platform::board::verify_runtime_identity(flash_bytes, flash_jedec_id)
            .unwrap_or_else(|error| panic!("Runtime hardware identity rejected: {error:?}"));
        crate::log_info_auto!("main", 
            "Runtime hardware identity: variant={} revision={} flash={} bytes",
            identity.variant_id,
            identity.silicon_revision,
            identity.flash_bytes
        );
        crate::log_info_auto!("main", 
            "Physical board revision source: {}",
            if identity.hardware_revision.is_some() { "verified" } else { "unavailable (OTA disabled)" }
        );
    }

    #[cfg(all(feature = "chip-esp32", feature = "ci-emulator"))]
    crate::log_info_auto!("main", "Runtime hardware identity check skipped: CI emulator build only");

    let mut settings = match store.load() {
        Ok(Some(saved)) => { crate::log_info_auto!("main", "Loaded saved Wi-Fi configuration and lamp settings."); saved }
        Ok(None) => { crate::log_info_auto!("main", "No valid saved configuration; starting first-time setup."); storage::Settings::defaults() }
        Err(_) => panic!("Could not read reserved configuration sector"),
    };
    #[cfg(feature = "ota-network-emulator-test")]
    settings.set_wifi(b"myssid", b"mypassword")
        .unwrap_or_else(|_| panic!("OTA emulator test credentials are invalid"));
    platform::health::mark(lunar_core::health::StartupMilestone::ConfigurationLoaded);

    #[cfg(feature = "storage-map-emulator-test")]
    {
        let mut expected = storage::Settings::defaults();
        expected.set_wifi(b"MoonLamp-MapTest", b"map-test-password-123").unwrap();
        expected.power = false;
        expected.brightness = 42;
        expected.scene = 2;
        store.save(&expected).unwrap_or_else(|_| panic!("Settings map initial write failed"));
        let first = store.load().unwrap_or_else(|_| panic!("Settings map first read failed"))
            .unwrap_or_else(|| panic!("Settings map did not commit its initial snapshot"));
        if first != expected {
            panic!("Settings map initial readback mismatch");
        }

        // Lamp-only updates must not damage or rewrite the Wi-Fi domain.
        expected.power = true;
        expected.brightness = 77;
        expected.scene = 1;
        store.save(&expected).unwrap_or_else(|_| panic!("Settings map lamp update failed"));
        let second = store.load().unwrap_or_else(|_| panic!("Settings map second read failed"))
            .unwrap_or_else(|| panic!("Settings map lost its committed snapshot"));
        if second != expected {
            panic!("Settings map lamp update or credential retention mismatch");
        }
        crate::log_info_auto!("main", "SETTINGS_MAP_EMULATOR_TEST: PASS");
        loop {
            core::future::pending::<()>().await;
        }
    }

    #[cfg(feature = "ota-confirm-test-candidate")]
    {
        match store.confirm_pending_ota() {
            Ok(true) => crate::log_info_auto!("main", "OTA_CONFIRM_TEST: CONFIRMED"),
            Ok(false) => crate::log_info_auto!("main", "OTA_CONFIRM_TEST: PERSISTED"),
            Err(_) => panic!("OTA confirmation test could not read or update otadata"),
        }
        loop {
            core::future::pending::<()>().await;
        }
    }

    if !settings.has_wifi() {
        crate::log_info_auto!("main", "Enter Wi-Fi credentials once; they will be saved on this device.");
        let mut ssid_buffer = [0u8; 32];
        let ssid_len = read_serial_line(&mut serial, "Wi-Fi SSID (maximum 32 bytes):", &mut ssid_buffer);
        let mut password_buffer = [0u8; 63];
        let password_len = read_serial_line(&mut serial, "Wi-Fi WPA2 password (8-63 bytes; input is not echoed):", &mut password_buffer);
        if settings.set_wifi(&ssid_buffer[..ssid_len], &password_buffer[..password_len]).is_err() {
            clear_buffer(&mut ssid_buffer);
            clear_buffer(&mut password_buffer);
            panic!("Invalid Wi-Fi credentials");
        }
        clear_buffer(&mut ssid_buffer);
        clear_buffer(&mut password_buffer);
        store.save(&settings).unwrap_or_else(|_| panic!("Could not save configuration to flash"));
        crate::log_info_auto!("main", "Configuration saved. Future boots reconnect automatically.");
    } else {
        crate::log_info_auto!("main", "Using saved Wi-Fi configuration; no serial input required.");
    }
    let stack = platform::network::start(
        peripherals.WIFI,
        peripherals.TIMG0,
        spawner,
        &settings,
    );
    control::initialize_state(settings.power, settings.brightness, settings.scene);
    spawner.spawn(control::server(stack, store, settings).unwrap());
    spawner.spawn(control::output_task().unwrap());
    #[cfg(all(feature = "chip-esp32", feature = "ota-network-emulator-test"))]
    spawner.spawn(ota_network_emulator_test_task(stack, flash).unwrap());
    #[cfg(all(feature = "chip-esp32", not(feature = "ota-network-emulator-test")))]
    {
        let button = esp_hal::gpio::Input::new(
            peripherals.GPIO0,
            esp_hal::gpio::InputConfig::default().with_pull(esp_hal::gpio::Pull::Up),
        );
        spawner.spawn(ota_button_task(stack, flash, button).unwrap());
        crate::log_info_auto!("main", "Development OTA trigger armed: after Wi-Fi connects, hold BOOT for 3 seconds.");
    }
    crate::log_info_auto!("main", "Moon Lamp control server task started on TCP port 80.");

    crate::log_info_auto!("main", "Wi-Fi station, DHCP and network monitoring are managed by the platform adapter.");
    crate::log_info_auto!("main", "Wi-Fi credentials and lamp settings are stored by the configuration adapter.");

    loop {
        core::future::pending::<()>().await;
    }
}

