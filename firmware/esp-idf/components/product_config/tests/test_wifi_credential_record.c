#include "moonlamp_wifi_credential_record.h"
#include <assert.h>
#include <stdio.h>
#include <string.h>
static void test_round_trip(void) {
    moonlamp_wifi_credentials_t in={0}, out={0};
    uint8_t data[MOONLAMP_WIFI_RECORD_MAX_BYTES]={0}; size_t n=0;
    in.ssid_length=8; memcpy(in.ssid,"LampNet1",8);
    in.password_length=13; memcpy(in.password,"test-password",13);
    assert(moonlamp_wifi_record_encode(&in,data,sizeof(data),&n)==MOONLAMP_WIFI_RECORD_OK);
    assert(n==28);
    assert(moonlamp_wifi_record_decode(data,n,&out)==MOONLAMP_WIFI_RECORD_OK);
    assert(out.ssid_length==in.ssid_length && out.password_length==in.password_length);
    assert(memcmp(out.ssid,in.ssid,in.ssid_length)==0);
    assert(memcmp(out.password,in.password,in.password_length)==0);
}
static void test_maximum_lengths(void) {
    moonlamp_wifi_credentials_t in={0}; uint8_t data[MOONLAMP_WIFI_RECORD_MAX_BYTES]; size_t n=0;
    in.ssid_length=MOONLAMP_WIFI_SSID_MAX_BYTES;
    in.password_length=MOONLAMP_WIFI_PASSWORD_MAX_BYTES;
    memset(in.ssid,'S',sizeof(in.ssid)); memset(in.password,'P',sizeof(in.password));
    assert(moonlamp_wifi_record_encode(&in,data,sizeof(data),&n)==MOONLAMP_WIFI_RECORD_OK);
    assert(n==sizeof(data));
}
static void test_invalid_lengths(void) {
    moonlamp_wifi_credentials_t in={0}; uint8_t data[MOONLAMP_WIFI_RECORD_MAX_BYTES]; size_t n=99;
    assert(moonlamp_wifi_record_encode(&in,data,sizeof(data),&n)==MOONLAMP_WIFI_RECORD_INVALID_LENGTH);
    assert(n==0);
    in.ssid_length=33;
    assert(moonlamp_wifi_record_encode(&in,data,sizeof(data),&n)==MOONLAMP_WIFI_RECORD_INVALID_LENGTH);
    in.ssid_length=1; in.password_length=65;
    assert(moonlamp_wifi_record_encode(&in,data,sizeof(data),&n)==MOONLAMP_WIFI_RECORD_INVALID_LENGTH);
}
static void test_malformed_records(void) {
    uint8_t data[]={'M','L','W','C',1,1,0,'x'};
    moonlamp_wifi_credentials_t out;
    memset(&out,0xA5,sizeof(out));
    assert(moonlamp_wifi_record_decode(data,sizeof(data)-1,&out)==MOONLAMP_WIFI_RECORD_INVALID_FORMAT);
    assert(out.ssid_length==0 && out.password_length==0);
    assert(moonlamp_wifi_record_decode(data,sizeof(data)+1,&out)==MOONLAMP_WIFI_RECORD_INVALID_FORMAT);
    data[4]=2;
    assert(moonlamp_wifi_record_decode(data,sizeof(data),&out)==MOONLAMP_WIFI_RECORD_UNSUPPORTED_VERSION);
    data[4]=1; data[0]='X';
    assert(moonlamp_wifi_record_decode(data,sizeof(data),&out)==MOONLAMP_WIFI_RECORD_INVALID_FORMAT);
}
static void test_short_output(void) {
    moonlamp_wifi_credentials_t in={0}; uint8_t data[16]; size_t n=99;
    in.ssid_length=1; in.ssid[0]='x';
    assert(moonlamp_wifi_record_encode(&in,data,7,&n)==MOONLAMP_WIFI_RECORD_BUFFER_TOO_SMALL);
    assert(n==0);
}
int main(void) {
    test_round_trip(); test_maximum_lengths(); test_invalid_lengths();
    test_malformed_records(); test_short_output();
    puts("Wi-Fi credential record tests passed"); return 0;
}
