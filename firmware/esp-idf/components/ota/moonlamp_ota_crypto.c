#include "moonlamp_ota_manifest.h"
#include <string.h>
#include "psa/crypto.h"
static const uint8_t RELEASE_PUBLIC_KEY[32]={
 0x2d,0xd7,0xe2,0xa1,0x42,0x0b,0x32,0xab,0x63,0x3a,0xec,0x59,0x96,0x6a,0x23,0x40,
 0xa7,0x27,0xfc,0xc0,0x5f,0xb8,0x16,0x28,0x8d,0x6f,0xf9,0x5a,0x75,0x4c,0x07,0x84
};
static const uint8_t SIGNATURE_DOMAIN[]="MOONLAMP-UPDATE-MANIFEST-V1";
bool moonlamp_ota_manifest_verify(const uint8_t *raw,size_t length) {
 moonlamp_ota_manifest_t m={0}; if(!moonlamp_ota_manifest_parse(raw,length,&m)) return false;
 uint8_t digest[32]={0}; size_t digest_len=0;
 if(psa_crypto_init()!=PSA_SUCCESS) return false;
 psa_status_t st=psa_hash_compute(PSA_ALG_SHA_256,RELEASE_PUBLIC_KEY,sizeof(RELEASE_PUBLIC_KEY),digest,sizeof(digest),&digest_len);
 if(st!=PSA_SUCCESS||digest_len!=sizeof(digest)||memcmp(digest,m.key_id,sizeof(m.key_id))!=0) return false;
 psa_key_attributes_t attr=PSA_KEY_ATTRIBUTES_INIT;
 psa_set_key_type(&attr,PSA_KEY_TYPE_ECC_PUBLIC_KEY(PSA_ECC_FAMILY_TWISTED_EDWARDS));
 psa_set_key_bits(&attr,255); psa_set_key_usage_flags(&attr,PSA_KEY_USAGE_VERIFY_MESSAGE);
 psa_set_key_algorithm(&attr,PSA_ALG_PURE_EDDSA);
 psa_key_id_t key=0;
 st=psa_import_key(&attr,RELEASE_PUBLIC_KEY,sizeof(RELEASE_PUBLIC_KEY),&key);
 psa_reset_key_attributes(&attr); if(st!=PSA_SUCCESS) return false;
 uint8_t payload[sizeof(SIGNATURE_DOMAIN)+MOONLAMP_OTA_MANIFEST_BODY_SIZE];
 memcpy(payload,SIGNATURE_DOMAIN,sizeof(SIGNATURE_DOMAIN));
 memcpy(payload+sizeof(SIGNATURE_DOMAIN),raw,MOONLAMP_OTA_MANIFEST_BODY_SIZE);
 st=psa_verify_message(key,PSA_ALG_PURE_EDDSA,payload,sizeof(payload),m.signature,sizeof(m.signature));
 (void)psa_destroy_key(key); memset(payload,0,sizeof(payload)); memset(digest,0,sizeof(digest));
 return st==PSA_SUCCESS;
}
