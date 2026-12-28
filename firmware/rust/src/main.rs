#![no_std]
#![feature(asm_experimental_arch)]
#![no_main]

extern crate alloc;

use core::cell::RefCell;

use embassy_executor::Spawner;
use lunar_core::ConfigStore;
use esp_hal::{
    flash::{Config as FlashConfig, Flash},
    ram,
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
static PROVISIONING_CONFIG_STORE: StaticCell<storage::FlashConfigStore<'static>> = StaticCell::new();
#[cfg(feature = "chip-esp32")]
static OTA_EXECUTOR: StaticCell<esp_rtos::embassy::Executor> = StaticCell::new();
#[cfg(feature = "chip-esp32")]
const OTA_THREAD_STACK_SIZE: usize = 16 * 1024;

#[cfg(feature = "chip-esp32")]
#[embassy_executor::task]
async fn ota_button_task(
    stack: embassy_net::Stack<'static>,
    flash: &'static storage::SharedFlash,
    button: esp_hal::gpio::Input<'static>,
) {
    use embassy_time::{Duration, Timer};
    use lunar_core::update::UpdateChannel;

    // This buffer is separate from the configuration store buffer because
    // both services can be active concurrently. It is claimed once and reused.
    let table_buffer = storage::ota_partition_table_buffer();
    // A BOOT press is accepted only after the button has first been observed
    // released since this task started. This prevents a held button from
    // retriggering OTA after a panic/reset during an update attempt.
    let mut button_armed = false;
    loop {
        let web_requested = crate::control::take_update_request();
        if !button.is_low() {
            button_armed = true;
        }
        let physical_requested = button_armed && button.is_low();
        if web_requested || physical_requested {
            if !web_requested {
                Timer::after(Duration::from_secs(3)).await;
                if !button.is_low() {
                    button_armed = true;
                    Timer::after(Duration::from_millis(100)).await;
                    continue;
                }
            }
            let channel = if web_requested {
                UpdateChannel::Stable
            } else {
                UpdateChannel::Development
            };
            crate::log_info_auto!(
                "main",
                "OTA requested through {} channel; fetching signed release from GitHub...",
                if web_requested { "stable" } else { "development" }
            );
            platform::device_status::begin_update();
            let ota_future = platform::ota::check_and_install(stack, flash, table_buffer, channel);
            let ota_future_size = core::mem::size_of_val(&ota_future);
            crate::log_info_auto!("main", "OTA operation future size: {} bytes", ota_future_size);
            report_heap("before OTA operation");

            match ota_future.await {
                Ok(()) => {
                    platform::device_status::set_stage(platform::device_status::OtaStage::Restarting);
                    crate::log_info_auto!("main", "OTA image activated; waiting for BOOT release before reboot.");
                    // GPIO0 must be high at reset or the ROM enters download mode.
                    while button.is_low() {
                        Timer::after(Duration::from_millis(100)).await;
                    }
                    crate::log_info_auto!("main", "Rebooting into the candidate slot.");
                    Timer::after(Duration::from_millis(250)).await;
                    esp_hal::system::software_reset();
                }
                Err(error) => {
                    platform::device_status::fail(1);
                    crate::log_error_auto!("main", "OTA check/install failed: {error:?}");
                }
            }

            report_heap("after OTA operation");
            // Require a release before rearming after every attempt. In
            // particular, a panic/reset while BOOT is held must not create an
            // automatic OTA retry loop on the next boot.
            while button.is_low() {
                Timer::after(Duration::from_millis(100)).await;
            }
            button_armed = true;
        }
        Timer::after(Duration::from_millis(100)).await;
    }
}

#[cfg(feature = "chip-esp32")]
fn run_ota_executor(
    stack: embassy_net::Stack<'static>,
    flash: &'static storage::SharedFlash,
    button: esp_hal::gpio::Input<'static>,
) -> ! {
    // Initialize and run the !Send executor on the worker thread itself.
    // The executor is never moved between RTOS threads.
    let executor = OTA_EXECUTOR.init(esp_rtos::embassy::Executor::new());
    executor.run(|ota_spawner| {
        ota_spawner.spawn(
            ota_button_task(stack, flash, button)
                .unwrap_or_else(|_| panic!("Could not reserve OTA button task slot")),
        );
    });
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
    crate::log_info_auto!("main", 
        "HEAP {stage}: size={} used={} free={} max_used={}",
        stats.size,
        stats.current_usage,
        stats.size.saturating_sub(stats.current_usage),
        stats.max_usage
    );
}

#[esp_rtos::main]
async fn main(spawner: Spawner) -> ! {
    let config = platform::board::hal_config();
    let peripherals = esp_hal::init(config);

    // Console routing is a board-profile decision, not a chip-family default.
    #[cfg(feature = "chip-esp32")]
    let _serial = platform::board::configure_console(peripherals.UART1, peripherals.GPIO3);
    #[cfg(feature = "chip-esp32s3")]
    let _serial = platform::board::configure_console(peripherals.UART1);

    // Wi-Fi's driver and scheduler require dynamic memory. Reclaim the
    // dedicated uninitialized RAM region and add a second bounded heap.
    esp_alloc::heap_allocator!(#[ram(reclaimed)] size: 64 * 1024);
    // The OTA task now keeps its large TLS/TCP workspace on-demand. Reuse
    // part of the recovered static RAM for a larger general-purpose heap.
    esp_alloc::heap_allocator!(size: 64 * 1024);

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

    // The provisioning supervisor owns a separate store handle; both handles serialize physical flash access.
    let provisioning_store = PROVISIONING_CONFIG_STORE.init(
        storage::FlashConfigStore::new(flash, storage::provisioning_partition_table_buffer())
            .unwrap_or_else(|_| panic!("Cannot initialize the provisioning settings store"))
    );
    provisioning_store.validate_partition_layout()
        .unwrap_or_else(|_| panic!("Provisioning settings store rejected the runtime partition layout"));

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

    let settings = match store.load() {
        Ok(Some(saved)) => { crate::log_info_auto!("main", "Loaded saved Wi-Fi configuration and lamp settings."); saved }
        Ok(None) => { crate::log_info_auto!("main", "No valid saved configuration; starting first-time setup."); storage::Settings::defaults() }
        Err(_) => panic!("Could not read reserved configuration sector"),
    };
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

    if settings.has_wifi() {
        crate::log_info_auto!("main", "Saved Wi-Fi credentials found; connecting without exposing the setup network.");
    } else {
        crate::log_info_auto!("main", "No saved Wi-Fi credentials; starting the WPA2 customer setup portal.");
    }
    let stack = platform::network::start(
        peripherals.WIFI,
        peripherals.TIMG0,
        spawner,
        &settings,
        provisioning_store,
    );
    control::initialize_state(settings.power, settings.brightness, settings.scene);
    spawner.spawn(control::server(stack, store, settings).unwrap());
    spawner.spawn(control::output_task().unwrap());
    #[cfg(feature = "chip-esp32")]
    {
        let button = esp_hal::gpio::Input::new(
            peripherals.GPIO0,
            esp_hal::gpio::InputConfig::default().with_pull(esp_hal::gpio::Pull::Up),
        );

        // OTA includes cryptographic verification and deep transport state
        // machines. Run it on a dedicated RTOS thread with its own 16 KiB
        // stack instead of consuming the main Embassy executor's 8 KiB stack.
        // The thread uses a separate Embassy executor so network timers and
        // async socket operations remain fully supported.
        match esp_rtos::thread::ThreadSpawner::try_new(OTA_THREAD_STACK_SIZE) {
            Ok(thread) => {
                let handle = thread
                    .with_name("lunar-ota")
                    .spawn(move || run_ota_executor(stack, flash, button));
                drop(handle); // Detached worker; it intentionally runs for the device lifetime.
                report_heap("after OTA worker stack allocation");
                crate::log_info_auto!(
                    "main",
                    "Development OTA trigger armed on dedicated {}-byte worker stack; release BOOT, then hold for 3 seconds.",
                    OTA_THREAD_STACK_SIZE
                );
            }
            Err(error) => {
                crate::log_error_auto!(
                    "main",
                    "Could not allocate the dedicated OTA worker stack ({} bytes): {error:?}; OTA button trigger disabled.",
                    OTA_THREAD_STACK_SIZE
                );
            }
        }
    }
    crate::log_info_auto!("main", "Moon Lamp control server task started on TCP port 80.");

    crate::log_info_auto!("main", "Wi-Fi station, DHCP and network monitoring are managed by the platform adapter.");
    crate::log_info_auto!("main", "Wi-Fi credentials and lamp settings are stored by the configuration adapter.");

    loop {
        core::future::pending::<()>().await;
    }
}

