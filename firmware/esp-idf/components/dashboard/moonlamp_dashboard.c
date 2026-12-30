#include "moonlamp_dashboard.h"

#include <inttypes.h>
#include <stdio.h>
#include <stdbool.h>
#include <string.h>

#include "esp_app_desc.h"
#include "esp_chip_info.h"
#include "esp_event.h"
#include "esp_log.h"
#include "esp_mac.h"
#include "esp_netif.h"
#include "esp_system.h"
#include "esp_timer.h"
#include "mdns.h"
#include "esp_http_server.h"
#include "moonlamp_connectivity.h"

static const char *TAG = "moon_dashboard";
static httpd_handle_t s_server;
static bool s_initialized;
static bool s_mdns_initialized;

static const char INDEX_HTML[] =
"<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\">"
"<meta name=\"viewport\" content=\"width=device-width,initial-scale=1\">"
"<meta name=\"color-scheme\" content=\"dark\"><title>Moon Lamp</title>"
"<style>"
":root{color-scheme:dark;font-family:system-ui,sans-serif;background:#10131b;color:#eef1f8}"
"body{margin:0;min-height:100vh;background:radial-gradient(ellipse at 50% -20%,#343b57,#10131b 65%)}"
"main{max-width:760px;margin:0 auto;padding:36px 20px}"
".top{display:flex;align-items:center;gap:14px;margin-bottom:30px}"
".moon{width:44px;height:44px;border-radius:50%;background:linear-gradient(135deg,#fff4c8,#b7a88c);box-shadow:0 0 28px #f5dca455}"
"h1{font-size:25px;margin:0}.sub{color:#a9b2c8;margin-top:4px;font-size:14px}"
".grid{display:grid;grid-template-columns:repeat(auto-fit,minmax(220px,1fr));gap:14px}"
".card{background:#1b2030;border:1px solid #343b50;border-radius:16px;padding:20px}"
".k{font-size:12px;text-transform:uppercase;letter-spacing:.08em;color:#a9b2c8}"
".v{font-size:20px;font-weight:650;margin-top:8px;overflow-wrap:anywhere}"
".small{font-size:13px;color:#a9b2c8;margin-top:8px}"
".dot{display:inline-block;width:9px;height:9px;border-radius:50%;background:#d6a34a;margin-right:8px}"
".online{background:#62d69b}.offline{background:#e17b78}"
"footer{color:#7f8aa4;font-size:12px;margin-top:22px}"
"</style></head><body><main>"
"<header class=\"top\"><div class=\"moon\"></div><div><h1>Moon Lamp</h1>"
"<div class=\"sub\">Local device dashboard</div></div></header>"
"<section class=\"grid\">"
"<article class=\"card\"><div class=\"k\">Device</div><div class=\"v\" id=\"version\">Loading…</div><div class=\"small\" id=\"uptime\">—</div></article>"
"<article class=\"card\"><div class=\"k\">Wi-Fi</div><div class=\"v\" id=\"network\">Loading…</div><div class=\"small\" id=\"ip\">—</div></article>"
"<article class=\"card\"><div class=\"k\">System health</div><div class=\"v\" id=\"heap\">—</div><div class=\"small\" id=\"chip\">—</div></article>"
"<article class=\"card\"><div class=\"k\">Firmware updates</div><div class=\"v\">Not available yet</div><div class=\"small\">OTA service is not enabled in this firmware build.</div></article>"
"<article class=\"card\"><div class=\"k\">Lamp controls</div><div class=\"v\">Hardware pending</div><div class=\"small\">Controls will appear when the production LED driver interface is selected and connected.</div></article>"
"</section><footer>Read-only local dashboard · Refreshes automatically · No cloud account required</footer>"
"</main><script>"
"const el=id=>document.getElementById(id);"
"async function refresh(){try{const r=await fetch('/api/v1/device',{cache:'no-store'});if(!r.ok)throw Error('HTTP '+r.status);const d=await r.json();"
"el('version').textContent=d.firmware_version||'Unknown';el('uptime').textContent='Uptime '+d.uptime_seconds+' seconds';"
"el('network').innerHTML='<span class=\"dot '+(d.network_state==='online'?'online':'offline')+'\"></span>'+d.network_state;"
"el('ip').textContent=d.ipv4||'No IPv4 address';el('heap').textContent=Math.round(d.free_heap_bytes/1024)+' KB free heap';"
"el('chip').textContent=d.chip+' · minimum free '+Math.round(d.minimum_free_heap_bytes/1024)+' KB';"
"}catch(e){el('network').textContent='Unavailable';el('ip').textContent='Device did not respond';}}"
"refresh();setInterval(refresh,3000);"
"</script></body></html>";

static const char *connectivity_name(moonlamp_connectivity_state_t state)
{
    switch (state) {
    case MOONLAMP_CONNECTIVITY_CONNECTING: return "connecting";
    case MOONLAMP_CONNECTIVITY_ONLINE: return "online";
    case MOONLAMP_CONNECTIVITY_RECONNECTING: return "reconnecting";
    case MOONLAMP_CONNECTIVITY_STOPPED:
    default: return "stopped";
    }
}

static void set_security_headers(httpd_req_t *request)
{
    httpd_resp_set_hdr(request, "Cache-Control", "no-store");
    httpd_resp_set_hdr(request, "X-Content-Type-Options", "nosniff");
    httpd_resp_set_hdr(request, "Referrer-Policy", "no-referrer");
    httpd_resp_set_hdr(request, "Content-Security-Policy",
                       "default-src 'none'; style-src 'unsafe-inline'; "
                       "script-src 'unsafe-inline'; connect-src 'self'; "
                       "base-uri 'none'; frame-ancestors 'none'");
}

static esp_err_t index_handler(httpd_req_t *request)
{
    set_security_headers(request);
    httpd_resp_set_type(request, "text/html; charset=utf-8");
    return httpd_resp_send(request, INDEX_HTML, HTTPD_RESP_USE_STRLEN);
}

static esp_err_t device_handler(httpd_req_t *request)
{
    char body[512];
    esp_netif_ip_info_t ip_info = {0};
    moonlamp_connectivity_status_t connectivity = {
        .state = MOONLAMP_CONNECTIVITY_STOPPED
    };
    const esp_app_desc_t *app = esp_app_get_description();
    esp_chip_info_t chip = {0};
    esp_chip_info(&chip);
    (void)moonlamp_connectivity_get_status(&connectivity);

    esp_netif_t *netif = esp_netif_get_handle_from_ifkey("WIFI_STA_DEF");
    if (netif != NULL) {
        (void)esp_netif_get_ip_info(netif, &ip_info);
    }

    char ip[16] = "0.0.0.0";
    if (ip_info.ip.addr != 0U) {
        (void)snprintf(ip, sizeof(ip), IPSTR, IP2STR(&ip_info.ip));
    }

    const int written = snprintf(
        body, sizeof(body),
        "{\"firmware_version\":\"%s\",\"uptime_seconds\":%" PRIu64
        ",\"network_state\":\"%s\",\"ipv4\":\"%s\""
        ",\"free_heap_bytes\":%u,\"minimum_free_heap_bytes\":%u"
        ",\"chip\":\"ESP32\",\"chip_revision\":%d}",
        app->version, (uint64_t)(esp_timer_get_time() / 1000000LL),
        connectivity_name(connectivity.state), ip,
        (unsigned)esp_get_free_heap_size(),
        (unsigned)esp_get_minimum_free_heap_size(), chip.revision);

    if (written < 0 || (size_t)written >= sizeof(body)) {
        httpd_resp_send_err(request, HTTPD_500_INTERNAL_SERVER_ERROR,
                            "status serialization failed");
        return ESP_FAIL;
    }
    set_security_headers(request);
    httpd_resp_set_type(request, "application/json");
    return httpd_resp_send(request, body, written);
}

static void start_mdns_once(void)
{
    if (s_mdns_initialized) {
        return;
    }

    uint8_t mac[6] = {0};
    if (esp_read_mac(mac, ESP_MAC_WIFI_STA) != ESP_OK) {
        ESP_LOGW(TAG, "Could not read station MAC for mDNS hostname");
        return;
    }

    char hostname[24];
    (void)snprintf(hostname, sizeof(hostname), "moonlamp-%02x%02x%02x",
                   mac[3], mac[4], mac[5]);

    esp_err_t result = mdns_init();
    if (result != ESP_OK && result != ESP_ERR_INVALID_STATE) {
        ESP_LOGW(TAG, "mDNS initialization failed: %s", esp_err_to_name(result));
        return;
    }
    result = mdns_hostname_set(hostname);
    if (result != ESP_OK) {
        ESP_LOGW(TAG, "mDNS hostname setup failed: %s", esp_err_to_name(result));
        return;
    }
    (void)mdns_instance_name_set("Moon Lamp");
    result = mdns_service_add("Moon Lamp", "_http", "_tcp", 80, NULL, 0);
    if (result != ESP_OK && result != ESP_ERR_INVALID_STATE) {
        ESP_LOGW(TAG, "mDNS HTTP service advertisement failed: %s",
                 esp_err_to_name(result));
        return;
    }

    s_mdns_initialized = true;
    ESP_LOGI(TAG, "Dashboard discovery name: http://%s.local/", hostname);
}

static esp_err_t start_server(void)
{
    if (s_server != NULL) {
        return ESP_OK;
    }

    httpd_config_t config = HTTPD_DEFAULT_CONFIG();
    config.server_port = 80;
    config.max_uri_handlers = 2;
    config.max_open_sockets = 4;
    config.stack_size = 4096;
    config.lru_purge_enable = true;

    esp_err_t result = httpd_start(&s_server, &config);
    if (result != ESP_OK) {
        s_server = NULL;
        return result;
    }

    const httpd_uri_t index_uri = {
        .uri = "/", .method = HTTP_GET, .handler = index_handler,
        .user_ctx = NULL
    };
    const httpd_uri_t device_uri = {
        .uri = "/api/v1/device", .method = HTTP_GET, .handler = device_handler,
        .user_ctx = NULL
    };

    result = httpd_register_uri_handler(s_server, &index_uri);
    if (result == ESP_OK) {
        result = httpd_register_uri_handler(s_server, &device_uri);
    }
    if (result != ESP_OK) {
        (void)httpd_stop(s_server);
        s_server = NULL;
        return result;
    }

    start_mdns_once();
    ESP_LOGI(TAG, "Local dashboard available at http://moonlamp-xxxxxx.local/");
    return ESP_OK;
}

static void stop_server(void)
{
    if (s_server != NULL) {
        (void)httpd_stop(s_server);
        s_server = NULL;
        ESP_LOGI(TAG, "Dashboard stopped while station has no IPv4 address");
    }
}

static void on_ip_event(void *argument, esp_event_base_t event_base,
                        int32_t event_id, void *event_data)
{
    (void)argument;
    (void)event_base;
    (void)event_data;

    if (event_id == IP_EVENT_STA_GOT_IP) {
        const esp_err_t result = start_server();
        if (result != ESP_OK) {
            ESP_LOGE(TAG, "Could not start local dashboard: %s",
                     esp_err_to_name(result));
        }
    } else if (event_id == IP_EVENT_STA_LOST_IP) {
        stop_server();
    }
}

esp_err_t moonlamp_dashboard_init(void)
{
    if (s_initialized) {
        return ESP_OK;
    }

    esp_err_t result = esp_event_handler_register(
        IP_EVENT, IP_EVENT_STA_GOT_IP, &on_ip_event, NULL);
    if (result != ESP_OK) {
        return result;
    }
    result = esp_event_handler_register(
        IP_EVENT, IP_EVENT_STA_LOST_IP, &on_ip_event, NULL);
    if (result != ESP_OK) {
        (void)esp_event_handler_unregister(
            IP_EVENT, IP_EVENT_STA_GOT_IP, &on_ip_event);
        return result;
    }

    s_initialized = true;

    /* Handle the case where DHCP completed before this component registered. */
    esp_netif_t *netif = esp_netif_get_handle_from_ifkey("WIFI_STA_DEF");
    esp_netif_ip_info_t ip_info = {0};
    if (netif != NULL && esp_netif_get_ip_info(netif, &ip_info) == ESP_OK &&
        ip_info.ip.addr != 0U) {
        result = start_server();
        if (result != ESP_OK) {
            ESP_LOGE(TAG, "Dashboard startup failed: %s", esp_err_to_name(result));
        }
    }
    return result;
}
