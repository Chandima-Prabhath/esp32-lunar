//! Allocation-free structured serial logging for firmware diagnostics.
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
#[cfg(all(not(feature="log-warn"),not(feature="log-info"),not(feature="log-debug"),not(feature="log-trace")))]
const MAX_LEVEL:Level=Level::Error;
#[inline]
pub fn emit(level:Level,module:&'static str,event:u16,args:fmt::Arguments<'_>) {
 if level<=MAX_LEVEL {
  let uptime_ms=esp_hal::time::Instant::now().duration_since_epoch().as_millis();
  esp_println::println!("[{uptime_ms:>10}ms] {level} {module} E{event:04X}: {args}");
 }
}
#[macro_export] macro_rules! log_error {($module:literal,$event:expr,$($arg:tt)*)=>{$crate::platform::logging::emit($crate::platform::logging::Level::Error,$module,$event,core::format_args!($($arg)*))};}
#[macro_export] macro_rules! log_warn {($module:literal,$event:expr,$($arg:tt)*)=>{$crate::platform::logging::emit($crate::platform::logging::Level::Warn,$module,$event,core::format_args!($($arg)*))};}
#[macro_export] macro_rules! log_info {($module:literal,$event:expr,$($arg:tt)*)=>{$crate::platform::logging::emit($crate::platform::logging::Level::Info,$module,$event,core::format_args!($($arg)*))};}
#[macro_export] macro_rules! log_debug {($module:literal,$event:expr,$($arg:tt)*)=>{$crate::platform::logging::emit($crate::platform::logging::Level::Debug,$module,$event,core::format_args!($($arg)*))};}
#[macro_export] macro_rules! log_trace {($module:literal,$event:expr,$($arg:tt)*)=>{$crate::platform::logging::emit($crate::platform::logging::Level::Trace,$module,$event,core::format_args!($($arg)*))};}
