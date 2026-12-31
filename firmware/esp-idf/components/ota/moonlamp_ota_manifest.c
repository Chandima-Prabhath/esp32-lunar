#include "moonlamp_ota_manifest.h"
#include <string.h>
#define MIN_IMAGE_SIZE 152U
#define MAX_IMAGE_SIZE 0x3E0000U
static uint16_t u16le(const uint8_t *p) { return (uint16_t)p[0] | (uint16_t)((uint16_t)p[1] << 8); }
static uint32_t u32le(const uint8_t *p) { return (uint32_t)p[0] | ((uint32_t)p[1] << 8) | ((uint32_t)p[2] << 16) | ((uint32_t)p[3] << 24); }
static bool valid_id(const uint8_t *p, size_t n) {
 bool ended=false, any=false;
 for(size_t i=0;i<n;i++){uint8_t c=p[i]; if(c==0){ended=true;continue;}
 if (ended || !((c >= 'a' && c <= 'z') || (c >= '0' && c <= '9') || c == '-')) {
   return false;
  }
  any = true;
 }
 return any;
}
bool moonlamp_ota_manifest_parse(const uint8_t *raw,size_t length,moonlamp_ota_manifest_t *out) {
 if(raw==NULL||out==NULL||length!=MOONLAMP_OTA_SIGNED_MANIFEST_SIZE) return false;
 if(memcmp(raw,"LUNARUP1",8)!=0||u16le(raw+8)!=1||u16le(raw+10)!=MOONLAMP_OTA_MANIFEST_BODY_SIZE) return false;
 if(raw[34]!=0||raw[35]!=0) return false;
 for(size_t i=140;i<MOONLAMP_OTA_MANIFEST_BODY_SIZE;i++) if(raw[i]!=0) return false;
 moonlamp_ota_manifest_t m={0};
 m.firmware_version=u32le(raw+12); m.security_version=u32le(raw+16);
 if(raw[20]!=1&&raw[20]!=2) return false;
 m.channel=(moonlamp_ota_channel_t)raw[20]; m.mcu_family=raw[21]; m.mcu_variant=u16le(raw+22);
 m.hardware_revision_min=u16le(raw+24); m.hardware_revision_max=u16le(raw+26);
 m.silicon_revision_min=u16le(raw+28); m.silicon_revision_max=u16le(raw+30);
 m.bootloader_abi=u16le(raw+32); m.minimum_flash_bytes=u32le(raw+36); m.image_size=u32le(raw+40);
 memcpy(m.product_id,raw+44,sizeof(m.product_id)); memcpy(m.board_id,raw+60,sizeof(m.board_id));
 memcpy(m.layout_id,raw+84,sizeof(m.layout_id)); memcpy(m.image_sha256,raw+100,sizeof(m.image_sha256));
 memcpy(m.key_id,raw+132,sizeof(m.key_id)); memcpy(m.signature,raw+152,sizeof(m.signature));
 if(m.firmware_version==0||m.hardware_revision_max<m.hardware_revision_min||
 m.silicon_revision_max<m.silicon_revision_min||m.mcu_family==0||m.mcu_variant==0||
 m.bootloader_abi==0||m.minimum_flash_bytes==0||m.image_size<MIN_IMAGE_SIZE||m.image_size>MAX_IMAGE_SIZE||
 !valid_id(m.product_id,sizeof(m.product_id))||!valid_id(m.board_id,sizeof(m.board_id))||
 !valid_id(m.layout_id,sizeof(m.layout_id))) return false;
 bool hash=false,key=false;
 for(size_t i=0;i<sizeof(m.image_sha256);i++) hash|=m.image_sha256[i]!=0;
 for(size_t i=0;i<sizeof(m.key_id);i++) key|=m.key_id[i]!=0;
 if(!hash||!key) return false;
 *out=m; return true;
}
