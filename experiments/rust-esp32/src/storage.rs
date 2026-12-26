//! Persistent Wi-Fi credentials and lamp settings in the board-profile CONFIG sector.
use esp_hal::{Blocking, flash::Flash};
use lunar_core::LampState;
pub const CONFIG_OFFSET:u32=0xA000;
const CONFIG_END:u32=0xB000;
const N:usize=128;
const CRC:usize=105;
#[derive(Clone,Copy)]
pub struct Settings{pub ssid:[u8;32],pub ssid_len:u8,pub password:[u8;63],pub password_len:u8,pub power:bool,pub brightness:u8,pub scene:u8}
impl Settings{
 pub const fn defaults()->Self{Self{ssid:[0;32],ssid_len:0,password:[0;63],password_len:0,power:true,brightness:65,scene:0}}
 pub fn has_wifi(&self)->bool{self.ssid_len>0&&self.password_len>=8}
 pub fn set_wifi(&mut self,s:&[u8],p:&[u8])->Result<(),()>{if s.is_empty()||s.len()>32||!(8..=63).contains(&p.len())||core::str::from_utf8(s).is_err()||core::str::from_utf8(p).is_err(){return Err(())}self.ssid=[0;32];self.password=[0;63];self.ssid[..s.len()].copy_from_slice(s);self.password[..p.len()].copy_from_slice(p);self.ssid_len=s.len() as u8;self.password_len=p.len() as u8;Ok(())}
 pub fn sync_lamp(&mut self,p:bool,b:u8,s:u8){let state=LampState::new(p,b,s);self.power=state.power;self.brightness=state.brightness;self.scene=state.scene as u8;}
 pub fn ssid_str(&self)->&str{core::str::from_utf8(&self.ssid[..self.ssid_len as usize]).unwrap_or("")}
 pub fn password_str(&self)->&str{core::str::from_utf8(&self.password[..self.password_len as usize]).unwrap_or("")}
}
pub fn load(f:&mut Flash<'static,Blocking>)->Result<Option<Settings>,()>{
 let mut words=[0u32;32];f.read(CONFIG_OFFSET,&mut words).map_err(|_|())?;
 let mut b=[0u8;N];for(i,w)in words.iter().enumerate(){b[i*4..i*4+4].copy_from_slice(&w.to_le_bytes())}
 let sl=b[5] as usize;let pl=b[6] as usize;
 if &b[..4]!=b"MLR1"||b[4]!=1||sl==0||sl>32||!(8..=63).contains(&pl)||b[7]>1||b[8]>100||b[9]>2||u32at(&b[CRC..CRC+4])!=crc(&b[..CRC])||core::str::from_utf8(&b[10..10+sl]).is_err()||core::str::from_utf8(&b[42..42+pl]).is_err(){return Ok(None)}
 let mut s=Settings::defaults();s.ssid[..sl].copy_from_slice(&b[10..10+sl]);s.password[..pl].copy_from_slice(&b[42..42+pl]);s.ssid_len=sl as u8;s.password_len=pl as u8;s.power=b[7]!=0;s.brightness=b[8];s.scene=b[9];Ok(Some(s))
}
pub fn save(f:&mut Flash<'static,Blocking>,s:&Settings)->Result<(),()>{
 if !s.has_wifi(){return Err(())}let mut b=[0xffu8;N];b[..4].copy_from_slice(b"MLR1");b[4]=1;b[5]=s.ssid_len;b[6]=s.password_len;b[7]=s.power as u8;b[8]=s.brightness.min(100);b[9]=s.scene.min(2);b[10..42].fill(0);b[42..105].fill(0);b[10..10+s.ssid_len as usize].copy_from_slice(&s.ssid[..s.ssid_len as usize]);b[42..42+s.password_len as usize].copy_from_slice(&s.password[..s.password_len as usize]);let checksum=crc(&b[..CRC]);b[CRC..CRC+4].copy_from_slice(&checksum.to_le_bytes());
 let mut w=[0xffff_ffffu32;32];for(i,c)in b.chunks_exact(4).enumerate(){w[i]=u32::from_le_bytes([c[0],c[1],c[2],c[3]])}
 // SAFETY: 0xA000..0xB000 is the dedicated CONFIG sector, outside mapped code/data and both OTA slots.
 unsafe{f.erase(CONFIG_OFFSET,CONFIG_END).map_err(|_|())?;}
 // SAFETY: same reserved, non-mapped sector; erase completed before programming.
 unsafe{f.write(CONFIG_OFFSET,&w).map_err(|_|())?;}Ok(())
}
fn u32at(b:&[u8])->u32{u32::from_le_bytes([b[0],b[1],b[2],b[3]])}
fn crc(b:&[u8])->u32{let mut c=!0u32;for x in b{c^=*x as u32;for _ in 0..8{c=(c>>1)^(0xedb8_8320&(0u32.wrapping_sub(c&1)))}}!c}
#[cfg(test)]mod tests{use super::*;#[test]fn crc_vector(){assert_eq!(crc(b"123456789"),0xcbf4_3926)}#[test]fn defaults(){let s=Settings::defaults();assert!(s.power);assert_eq!(s.brightness,65);assert!(!s.has_wifi())}}
