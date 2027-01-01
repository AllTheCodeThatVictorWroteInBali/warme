/// Optional UTC wall-clock time (None before first sync or after RTC loss).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct UnixEpochS(pub u64);


/// Fixed-point relative humidity in hundredths of a percent (e.g. 4520 = 45.20%).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct HumidityBp(pub u16);

/// Fixed-point temperature in hundredths of a degree Celsius (e.g. 2150 = 21.50 C).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct TempMilliC(pub i32);


#[cfg(test)]
mod tests {

    use super::*;

    
}