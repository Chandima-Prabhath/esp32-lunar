//! Allocation-free structured serial logging for firmware diagnostics.
//! Format-string-derived event IDs are deterministic across builds.
use core::fmt;
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub enum Level { Error = 1, Warn = 2, Info = 3, Debug = 4, Trace = 5 }
impl fmt::Display for Level {
 fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
  f.write_str(match self { Self::Error=>"ERROR",Self::Warn=>"WARN",Self::Info=>"INFO",Self::Debug=>"DEBUG",Self::Trace=>"TRACE" })
 }
}
#[cfg(feature="log-trace")] const MAX_LEVEL:Level=Level::Trace;
#[cfg(all(not(feature="log-trace"),feature="log-debug"))] const MAX_LEVEL:Level=Level::Debug;
#[cfg(all(not(feature="log-debug"),feature="log-info"))] const MAX_LEVEL:Level=Level::Info;
#[cfg(all(not(feature="log-info"),feature="log-warn"))] const MAX_LEVEL:Level=Level::Warn;
#[cfg(all(feature="log-error", not(feature="log-warn")))]
const MAX_LEVEL:Level=Level::Error;
#[cfg(not(any(feature="log-error",feature="log-warn",feature="log-info",feature="log-debug",feature="log-trace")))]
const MAX_LEVEL:Level=Level::Info;
pub const fn event_id(message:&str)->u32 {
 let bytes=message.as_bytes(); let mut hash=0x811c_9dc5u32; let mut i=0;
 while i<bytes.len(){hash^=bytes[i] as u32;hash=hash.wrapping_mul(0x0100_0193);i+=1;}
 hash
}
#[inline]
pub fn emit(level:Level,module:&'static str,event:u32,args:fmt::Arguments<'_>){
 if level<=MAX_LEVEL {
  let uptime_ms=esp_hal::time::Instant::now().duration_since_epoch().as_millis();
  esp_println::println!("[{uptime_ms:>10}ms] {level} {module} E{event:08X}: {args}");
 }
}
#[macro_export] macro_rules! log_error {($module:literal,$event:expr,$($arg:tt)*)=>{$crate::platform::logging::emit($crate::platform::logging::Level::Error,$module,$event,core::format_args!($($arg)*))};}
#[macro_export] macro_rules! log_warn {($module:literal,$event:expr,$($arg:tt)*)=>{$crate::platform::logging::emit($crate::platform::logging::Level::Warn,$module,$event,core::format_args!($($arg)*))};}
#[macro_export] macro_rules! log_info {($module:literal,$event:expr,$($arg:tt)*)=>{$crate::platform::logging::emit($crate::platform::logging::Level::Info,$module,$event,core::format_args!($($arg)*))};}
#[macro_export] macro_rules! log_debug {($module:literal,$event:expr,$($arg:tt)*)=>{$crate::platform::logging::emit($crate::platform::logging::Level::Debug,$module,$event,core::format_args!($($arg)*))};}
#[macro_export] macro_rules! log_trace {($module:literal,$event:expr,$($arg:tt)*)=>{$crate::platform::logging::emit($crate::platform::logging::Level::Trace,$module,$event,core::format_args!($($arg)*))};}
#[macro_export] macro_rules! log_error_auto {($module:literal,$format:literal $(,$arg:expr)* $(,)?)=>{$crate::platform::logging::emit($crate::platform::logging::Level::Error,$module,$crate::platform::logging::event_id($format),core::format_args!($format $(,$arg)*))};}
#[macro_export] macro_rules! log_warn_auto {($module:literal,$format:literal $(,$arg:expr)* $(,)?)=>{$crate::platform::logging::emit($crate::platform::logging::Level::Warn,$module,$crate::platform::logging::event_id($format),core::format_args!($format $(,$arg)*))};}
#[macro_export] macro_rules! log_info_auto {($module:literal,$format:literal $(,$arg:expr)* $(,)?)=>{$crate::platform::logging::emit($crate::platform::logging::Level::Info,$module,$crate::platform::logging::event_id($format),core::format_args!($format $(,$arg)*))};}
#[macro_export] macro_rules! log_debug_auto {($module:literal,$format:literal $(,$arg:expr)* $(,)?)=>{$crate::platform::logging::emit($crate::platform::logging::Level::Debug,$module,$crate::platform::logging::event_id($format),core::format_args!($format $(,$arg)*))};}
#[macro_export] macro_rules! log_trace_auto {($module:literal,$format:literal $(,$arg:expr)* $(,)?)=>{$crate::platform::logging::emit($crate::platform::logging::Level::Trace,$module,$crate::platform::logging::event_id($format),core::format_args!($format $(,$arg)*))};}
#[cfg(test)] mod tests { use super::event_id; #[test] fn ids_are_stable_and_distinct(){assert_eq!(event_id("wifi connected"),event_id("wifi connected"));assert_ne!(event_id("wifi connected"),event_id("wifi disconnected"));} }
