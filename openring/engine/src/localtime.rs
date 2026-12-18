//! The local UTC offset at a time, from the C library: it honours `TZ`,
//! which the launcher sets from the phone's zone (`--tz`), as oura-link's
//! clock sync relies on too.

/// Seconds east of UTC at `unix`, in the process's time zone; 0 when the C
/// library can't say.
pub fn utc_offset_s(unix: i64) -> i64 {
    let t = unix as libc::time_t;
    // SAFETY: `localtime_r` writes only into the zeroed `tm` we pass.
    unsafe {
        let mut tm: libc::tm = std::mem::zeroed();
        if libc::localtime_r(&t, &mut tm).is_null() {
            return 0;
        }
        tm.tm_gmtoff as i64
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn an_offset_is_within_a_day() {
        let o = super::utc_offset_s(1_764_630_000);
        assert!(o.abs() <= 14 * 3600, "{o}");
    }
}
