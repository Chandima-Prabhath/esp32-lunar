#include "moonlamp_ota_manifest.h"
#include <assert.h>
#include <stdio.h>
#include <string.h>
static void p16(uint8_t*p,uint16_t v){p[0]=(uint8_t)v;p[1]=(uint8_t)(v>>8);}
static void p32(uint8_t*p,uint32_t v){p[0]=(uint8_t)v;p[1]=(uint8_t)(v>>8);p[2]=(uint8_t)(v>>16);p[3]=(uint8_t)(v>>24);}
static void sample(uint8_t*r){memset(r,0,MOONLAMP_OTA_SIGNED_MANIFEST_SIZE);memcpy(r,"LUNARUP1",8);p16(r+8,1);p16(r+10,152);p32(r+12,7);p32(r+16,1);r[20]=2;r[21]=1;p16(r+22,1);p16(r+28,301);p16(r+30,301);p16(r+32,2);p32(r+36,4194304);p32(r+40,4096);memcpy(r+44,"moonlamp",8);memcpy(r+60,"esp32-prototype",15);memcpy(r+84,"lunar-esp32-idf-ab-v1",21);memset(r+100,0x5a,32);memset(r+132,0x11,8);memset(r+152,0xa5,64);}
int main(void){uint8_t r[216];moonlamp_ota_manifest_t m;sample(r);
 assert(moonlamp_ota_manifest_parse(r,sizeof(r),&m));assert(m.firmware_version==7&&m.image_size==4096&&m.channel==MOONLAMP_OTA_CHANNEL_DEVELOPMENT);
 assert(!moonlamp_ota_manifest_parse(r,215,&m));assert(!moonlamp_ota_manifest_parse(NULL,216,&m));assert(!moonlamp_ota_manifest_parse(r,216,NULL));
 r[0]^=1;assert(!moonlamp_ota_manifest_parse(r,216,&m));r[0]^=1;r[8]=2;assert(!moonlamp_ota_manifest_parse(r,216,&m));r[8]=1;
 r[34]=1;assert(!moonlamp_ota_manifest_parse(r,216,&m));r[34]=0;r[140]=1;assert(!moonlamp_ota_manifest_parse(r,216,&m));r[140]=0;
 r[20]=3;assert(!moonlamp_ota_manifest_parse(r,216,&m));r[20]=2;p32(r+40,0);assert(!moonlamp_ota_manifest_parse(r,216,&m));p32(r+40,4096);
 r[60]='E';assert(!moonlamp_ota_manifest_parse(r,216,&m));puts("OTA manifest parser tests passed");return 0;}
