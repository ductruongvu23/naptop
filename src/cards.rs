//! The graphics cards of this PC, for people who pick the one that their wallpapers run on.
#![allow(unsafe_code)]

use windows::Win32::Foundation::LUID;
use windows::Win32::Graphics::Dxgi::*;
use windows_core::Result;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Card {
    /// Stays the same when Windows starts again. A LUID does not.
    pub id: String,
    pub name: String,
    pub luid: LUID,
}

/// The one of the primary display comes first.
/// shortcut: cards of the same model count as one, number them when somebody has such a PC
pub fn all() -> Vec<Card> {
    let mut all: Vec<Card> = Vec::new();
    // SAFETY: Plain DXGI calls that only read.
    unsafe {
        let Ok(factory) = CreateDXGIFactory1::<IDXGIFactory1>() else {
            return all;
        };
        for i in 0.. {
            let Ok(card) = factory.EnumAdapters1(i) else {
                break;
            };
            let Ok(d) = card.GetDesc1() else { continue };
            let id = format!(
                "{:04x}-{:04x}-{:08x}-{:02x}",
                d.VendorId, d.DeviceId, d.SubSysId, d.Revision
            );
            let real = d.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 == 0;
            // A virtual display brings the card that draws for it along once more.
            if real && all.iter().all(|c| c.id != id) {
                let len = d.Description.iter().position(|c| *c == 0);
                let name = &d.Description[..len.unwrap_or(d.Description.len())];
                all.push(Card {
                    id,
                    name: String::from_utf16_lossy(name).trim().to_string(),
                    luid: d.AdapterLuid,
                });
            }
        }
    }
    all
}

/// None when it is not in this PC any more.
pub fn find(id: &str) -> Option<Card> {
    all().into_iter().find(|c| c.id == id)
}

pub fn adapter(id: LUID) -> Result<IDXGIAdapter> {
    // SAFETY: Plain DXGI calls; the factory owns nothing of ours.
    unsafe {
        let factory: IDXGIFactory4 = CreateDXGIFactory1()?;
        factory.EnumAdapterByLuid(id)
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// For tests that draw: the display's own card, and every other one that could do it.
    pub fn each() -> Vec<Option<Card>> {
        let own = crate::desktop::monitors().pop().and_then(|m| m.card);
        let others = all().into_iter().filter(|c| Some(c.luid) != own);
        [None].into_iter().chain(others.map(Some)).collect()
    }

    #[test]
    fn every_card_is_there_once_and_can_be_found_again() {
        let all = all();
        for (i, card) in all.iter().enumerate() {
            assert!(!card.name.is_empty());
            assert!(all[..i].iter().all(|c| c.id != card.id), "{all:?}");
            assert_eq!(find(&card.id).as_ref(), Some(card));
            assert!(adapter(card.luid).is_ok());
        }
        assert_eq!(find("no such card"), None);
    }
}
