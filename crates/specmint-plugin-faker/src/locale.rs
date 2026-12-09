use schemars::JsonSchema;
use serde::Deserialize;

macro_rules! faker_locales {
    ($($(#[$attr:meta])* $variant:ident => $code:literal,)+) => {
        #[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, JsonSchema)]
        pub enum FakerLocale {
            $(
                $(#[$attr])*
                #[serde(rename = $code)]
                $variant,
            )+
        }

        impl FakerLocale {
            pub fn code(self) -> &'static str {
                match self {
                    $(Self::$variant => $code,)+
                }
            }
        }
    };
}

faker_locales! {
    AfZa => "af_ZA",
    Ar => "ar",
    Az => "az",
    BnBd => "bn_BD",
    CsCz => "cs_CZ",
    Cy => "cy",
    Da => "da",
    De => "de",
    DeAt => "de_AT",
    DeCh => "de_CH",
    Dv => "dv",
    El => "el",
    #[default]
    En => "en",
    EnAu => "en_AU",
    EnAuOcker => "en_AU_ocker",
    EnBork => "en_BORK",
    EnCa => "en_CA",
    EnGb => "en_GB",
    EnGh => "en_GH",
    EnHk => "en_HK",
    EnIe => "en_IE",
    EnIn => "en_IN",
    EnNg => "en_NG",
    EnNp => "en_NP",
    EnUs => "en_US",
    EnZa => "en_ZA",
    Eo => "eo",
    Es => "es",
    EsMx => "es_MX",
    Fa => "fa",
    Fi => "fi",
    Fr => "fr",
    FrBe => "fr_BE",
    FrCa => "fr_CA",
    FrCh => "fr_CH",
    FrLu => "fr_LU",
    FrSn => "fr_SN",
    He => "he",
    Hr => "hr",
    Hu => "hu",
    Hy => "hy",
    IdId => "id_ID",
    It => "it",
    Ja => "ja",
    KaGe => "ka_GE",
    Ko => "ko",
    KuCkb => "ku_ckb",
    KuKmrLatin => "ku_kmr_latin",
    Lv => "lv",
    Mk => "mk",
    MnMnCyrl => "mn_MN_cyrl",
    NbNo => "nb_NO",
    Ne => "ne",
    Nl => "nl",
    NlBe => "nl_BE",
    Pl => "pl",
    PtBr => "pt_BR",
    PtPt => "pt_PT",
    Ro => "ro",
    RoMd => "ro_MD",
    Ru => "ru",
    Sk => "sk",
    SlSi => "sl_SI",
    SrRsLatin => "sr_RS_latin",
    Sv => "sv",
    TaIn => "ta_IN",
    Th => "th",
    Tr => "tr",
    Uk => "uk",
    Ur => "ur",
    UzUzLatin => "uz_UZ_latin",
    Vi => "vi",
    YoNg => "yo_NG",
    ZhCn => "zh_CN",
    ZhTw => "zh_TW",
    ZuZa => "zu_ZA",
}

impl FakerLocale {
    pub fn import_name(self) -> String {
        let mut parts = self.code().split('_');
        let language = parts.next().unwrap_or_default().to_uppercase();
        let region: String = parts.map(|part| format!("_{part}")).collect();
        format!("faker{language}{region}")
    }
}
