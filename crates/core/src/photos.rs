//! Real photographs for the wallpaper and lock screen, from Unsplash under the Unsplash License
//! (free to use, no permission or credit needed: https://unsplash.com/license). Nothing is carried
//! in the program: a small picture is fetched for the preview, and the full 1920 picture only when
//! it is chosen. No drawings, no generated pictures.
pub struct Photo {
    pub name: &'static str,
    pub id: &'static str,
}
pub const PHOTOS: [Photo; 18] = [
    Photo { name: "Mountain lake", id: "1493246507139-91e8fad9978e" },
    Photo { name: "Mountains in cloud", id: "1506905925346-21bda4d32df4" },
    Photo { name: "Starry mountains", id: "1519681393784-d120267933ba" },
    Photo { name: "Forest", id: "1441974231531-c6227db76b6e" },
    Photo { name: "Waterfall", id: "1433086966358-54859d0ed716" },
    Photo { name: "Beach", id: "1507525428034-b723cf961d3e" },
    Photo { name: "Ocean", id: "1518837695005-2083093ee35b" },
    Photo { name: "Coffee", id: "1495474472287-4d71bcdd2085" },
    Photo { name: "City at night", id: "1514565131-fce0801e5785" },
    Photo { name: "City", id: "1477959858617-67f85cf4f1df" },
    Photo { name: "Lion", id: "1546182990-dffeafbe841d" },
    Photo { name: "Desert road", id: "1500530855697-b586d89ba3ee" },
    Photo { name: "New Year 2027", id: "1492684223066-81342ee5ff30" },
    Photo { name: "Magic castle", id: "1518709268805-4e9042af9f23" },
    Photo { name: "Vintage town", id: "1467269204594-9661b134dd2b" },
    Photo { name: "Dark storm", id: "1478760329108-5c3ed9d495a0" },
    Photo { name: "Galaxy", id: "1502134249126-9f3755a50d78" },
    Photo { name: "Cafe coffee", id: "1445116572660-236099ec97a0" },
];
impl Photo {
    pub fn preview(&self) -> String {
        format!("https://images.unsplash.com/photo-{}?w=640&h=360&fit=crop&q=80", self.id)
    }
    pub fn full(&self) -> String {
        format!("https://images.unsplash.com/photo-{}?w=1920&h=1080&fit=crop&q=85", self.id)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn every_photo_has_a_preview_and_a_full_picture() {
        for p in PHOTOS {
            assert!(p.preview().starts_with("https://images.unsplash.com/photo-") && p.preview().contains("w=640"));
            assert!(p.full().contains("w=1920"));
        }
    }
}
