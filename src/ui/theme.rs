#[derive(Clone, Copy, Debug)]
pub(crate) struct Palette {
    pub background: [u8; 3],
    pub strip: [u8; 3],
    pub surface: [u8; 3],
    pub hover: [u8; 3],
    pub border: [u8; 3],
    pub text: [u8; 3],
    pub muted: [u8; 3],
    pub accent: [u8; 3],
    pub selection: [u8; 3],
    pub danger: [u8; 3],
    pub success: [u8; 3],
    pub warning: [u8; 3],
}
impl Default for Palette {
    fn default() -> Self {
        Self::new(0)
    }
}
impl Palette {
    /// API content shares the terminal canvas and app chrome. Only actions,
    /// focus and request status introduce accent colors.
    pub fn api_client(mut self) -> Self {
        if self.background == [0; 3] {
            return self;
        }
        let canvas = self.background;
        let blend = |percent: u16| {
            std::array::from_fn(|i| {
                ((canvas[i] as u16 * (100 - percent) + self.text[i] as u16 * percent) / 100) as u8
            })
        };
        let light = canvas[0] > 128;
        self.surface = canvas;
        self.background = if light { [255; 3] } else { blend(3) };
        self.hover = blend(8);
        self.border = blend(if light { 20 } else { 12 });
        self.accent = if light { [37, 99, 235] } else { [96, 165, 250] };
        self.selection = if light { [219, 234, 254] } else { [27, 43, 67] };
        self
    }

    pub fn settings(mut self) -> Self {
        match self.background {
            [246, 246, 246] => {
                self.text = [32; 3];
                self.muted = [85; 3];
                self.hover = [216; 3];
                self.border = [164; 3];
            }
            [0, 0, 0] => {}
            _ => {
                self.text = [238; 3];
                self.muted = [190; 3];
                self.surface = [28; 3];
                self.border = [64; 3];
            }
        }
        self.accent = self.text;
        self.selection = self.hover;
        self
    }
    pub fn new(theme: u8) -> Self {
        match theme {
            1 => Self {
                background: [246, 246, 246],
                strip: [226; 3],
                surface: [255, 255, 255],
                hover: [216; 3],
                border: [164; 3],
                text: [32; 3],
                muted: [85; 3],
                accent: [64; 3],
                selection: [220; 3],
                danger: [160, 20, 28],
                success: [16, 112, 53],
                warning: [128, 83, 0],
            },
            2 => Self {
                background: [0, 0, 0],
                strip: [20, 20, 20],
                surface: [0, 0, 0],
                hover: [48, 48, 48],
                border: [128, 128, 128],
                text: [255, 255, 255],
                muted: [224, 224, 224],
                accent: [255; 3],
                selection: [40, 40, 40],
                danger: [255, 153, 153],
                success: [128, 255, 128],
                warning: [255, 218, 128],
            },
            _ => Self {
                background: crate::terminal::palette::BACKGROUND,
                strip: [45, 45, 45],
                surface: [28; 3],
                hover: [55, 55, 55],
                border: [64; 3],
                text: [238; 3],
                muted: [170; 3],
                accent: [190; 3],
                selection: [48; 3],
                danger: [235, 153, 153],
                success: [98, 215, 145],
                warning: [225, 181, 100],
            },
        }
    }
}
