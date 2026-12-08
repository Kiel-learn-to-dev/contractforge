//! Điều hướng màn hình: enum `Screen` và màn hình đang mở.

/// Chín mục của thanh bên, theo đúng thứ tự hiển thị.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Screen {
    Dashboard,
    Customers,
    Products,
    Templates,
    Contracts,
    Generate,
    Batch,
    Quotations,
    Settings,
}

impl Screen {
    pub const ALL: [Screen; 9] = [
        Screen::Dashboard,
        Screen::Customers,
        Screen::Products,
        Screen::Templates,
        Screen::Contracts,
        Screen::Generate,
        Screen::Batch,
        Screen::Quotations,
        Screen::Settings,
    ];

    /// Tiêu đề hiện trên thanh bên và trên đầu màn hình.
    pub fn title(self) -> &'static str {
        match self {
            Screen::Dashboard => "Dashboard",
            Screen::Customers => "Khách hàng",
            Screen::Products => "Sản phẩm",
            Screen::Templates => "Mẫu hợp đồng",
            Screen::Contracts => "DS hợp đồng",
            Screen::Generate => "Sinh hợp đồng",
            Screen::Batch => "Sinh hàng loạt",
            Screen::Quotations => "Báo giá",
            Screen::Settings => "Cài đặt",
        }
    }

    /// Vị trí trong thanh bên (0-based).
    pub fn index(self) -> i32 {
        Self::ALL
            .iter()
            .position(|screen| *screen == self)
            .map_or(0, |position| i32::try_from(position).unwrap_or(0))
    }

    /// Màn hình ứng với vị trí trên thanh bên; ngoài phạm vi thì None.
    pub fn from_index(index: i32) -> Option<Screen> {
        usize::try_from(index)
            .ok()
            .and_then(|index| Self::ALL.get(index).copied())
    }
}

/// Màn hình đang mở trên thanh bên. Không giữ lịch sử: "Quay lại" là đi lên màn cha
/// trong cùng một mục (nút BackLink của từng màn con), không phải lùi giữa các mục.
#[derive(Debug)]
pub struct Nav {
    current: Screen,
}

impl Default for Nav {
    fn default() -> Self {
        Self {
            current: Screen::Dashboard,
        }
    }
}

impl Nav {
    pub fn current(&self) -> Screen {
        self.current
    }

    pub fn navigate(&mut self, screen: Screen) {
        self.current = screen;
    }
}

#[cfg(test)]
mod tests {
    use super::{Nav, Screen};

    #[test]
    fn navigate_sets_current_screen() {
        let mut nav = Nav::default();
        assert_eq!(nav.current(), Screen::Dashboard);
        nav.navigate(Screen::Products);
        assert_eq!(nav.current(), Screen::Products);
    }

    #[test]
    fn index_round_trips() {
        for screen in Screen::ALL {
            assert_eq!(Screen::from_index(screen.index()), Some(screen));
        }
        assert_eq!(Screen::from_index(9), None);
        assert_eq!(Screen::from_index(-1), None);
    }
}
