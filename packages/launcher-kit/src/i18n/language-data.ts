// The languages the console suggests, with their own names, direction and default flag, and every flag code. The first
// ones, up to `READY_MADE`, have built-in texts. `pnpm gen:launcher-text` writes this to sdk/spec/languages.json for
// the other checkers and the console.

export interface KnownLanguage {
  id: string;
  /** Its own name, as the player's picker shows it. */
  name: string;
  /** Its English name, as the console lists it. */
  english: string;
  dir: "ltr" | "rtl";
  /** Its flag unless the customer picks another, null for none. */
  flag: string | null;
}

/** The languages with built-in texts, in picker order. */
export const READY_MADE = ["en", "he", "es", "pt-BR"] as const;

export const KNOWN_LANGUAGES: readonly KnownLanguage[] = [
  { id: "en", name: "English", english: "English", dir: "ltr", flag: "us" },
  { id: "he", name: "עברית", english: "Hebrew", dir: "rtl", flag: "il" },
  { id: "es", name: "Español", english: "Spanish", dir: "ltr", flag: "es" },
  { id: "pt-BR", name: "Português (Brasil)", english: "Portuguese (Brazil)", dir: "ltr", flag: "br" },
  { id: "af", name: "Afrikaans", english: "Afrikaans", dir: "ltr", flag: "za" },
  { id: "am", name: "አማርኛ", english: "Amharic", dir: "ltr", flag: "et" },
  { id: "ar", name: "العربية", english: "Arabic", dir: "rtl", flag: "sa" },
  { id: "az", name: "Azərbaycanca", english: "Azerbaijani", dir: "ltr", flag: "az" },
  { id: "be", name: "Беларуская", english: "Belarusian", dir: "ltr", flag: "by" },
  { id: "bg", name: "Български", english: "Bulgarian", dir: "ltr", flag: "bg" },
  { id: "bn", name: "বাংলা", english: "Bangla", dir: "ltr", flag: "bd" },
  { id: "bs", name: "Bosanski", english: "Bosnian", dir: "ltr", flag: "ba" },
  { id: "ca", name: "Català", english: "Catalan", dir: "ltr", flag: "es-ct" },
  { id: "cs", name: "Čeština", english: "Czech", dir: "ltr", flag: "cz" },
  { id: "cy", name: "Cymraeg", english: "Welsh", dir: "ltr", flag: "gb-wls" },
  { id: "da", name: "Dansk", english: "Danish", dir: "ltr", flag: "dk" },
  { id: "de", name: "Deutsch", english: "German", dir: "ltr", flag: "de" },
  { id: "el", name: "Ελληνικά", english: "Greek", dir: "ltr", flag: "gr" },
  { id: "et", name: "Eesti", english: "Estonian", dir: "ltr", flag: "ee" },
  { id: "eu", name: "Euskara", english: "Basque", dir: "ltr", flag: "es-pv" },
  { id: "fa", name: "فارسی", english: "Persian", dir: "rtl", flag: "ir" },
  { id: "fi", name: "Suomi", english: "Finnish", dir: "ltr", flag: "fi" },
  { id: "fil", name: "Filipino", english: "Filipino", dir: "ltr", flag: "ph" },
  { id: "fr", name: "Français", english: "French", dir: "ltr", flag: "fr" },
  { id: "ga", name: "Gaeilge", english: "Irish", dir: "ltr", flag: "ie" },
  { id: "gl", name: "Galego", english: "Galician", dir: "ltr", flag: "es-ga" },
  { id: "hi", name: "हिन्दी", english: "Hindi", dir: "ltr", flag: "in" },
  { id: "hr", name: "Hrvatski", english: "Croatian", dir: "ltr", flag: "hr" },
  { id: "hu", name: "Magyar", english: "Hungarian", dir: "ltr", flag: "hu" },
  { id: "hy", name: "Հայերեն", english: "Armenian", dir: "ltr", flag: "am" },
  { id: "id", name: "Bahasa Indonesia", english: "Indonesian", dir: "ltr", flag: "id" },
  { id: "is", name: "Íslenska", english: "Icelandic", dir: "ltr", flag: "is" },
  { id: "it", name: "Italiano", english: "Italian", dir: "ltr", flag: "it" },
  { id: "ja", name: "日本語", english: "Japanese", dir: "ltr", flag: "jp" },
  { id: "ka", name: "ქართული", english: "Georgian", dir: "ltr", flag: "ge" },
  { id: "kk", name: "Қазақ тілі", english: "Kazakh", dir: "ltr", flag: "kz" },
  { id: "km", name: "ខ្មែរ", english: "Khmer", dir: "ltr", flag: "kh" },
  { id: "ko", name: "한국어", english: "Korean", dir: "ltr", flag: "kr" },
  { id: "lo", name: "ລາວ", english: "Lao", dir: "ltr", flag: "la" },
  { id: "lt", name: "Lietuvių", english: "Lithuanian", dir: "ltr", flag: "lt" },
  { id: "lv", name: "Latviešu", english: "Latvian", dir: "ltr", flag: "lv" },
  { id: "mk", name: "Македонски", english: "Macedonian", dir: "ltr", flag: "mk" },
  { id: "mn", name: "Монгол", english: "Mongolian", dir: "ltr", flag: "mn" },
  { id: "ms", name: "Bahasa Melayu", english: "Malay", dir: "ltr", flag: "my" },
  { id: "my", name: "မြန်မာ", english: "Burmese", dir: "ltr", flag: "mm" },
  { id: "nb", name: "Norsk", english: "Norwegian", dir: "ltr", flag: "no" },
  { id: "ne", name: "नेपाली", english: "Nepali", dir: "ltr", flag: "np" },
  { id: "nl", name: "Nederlands", english: "Dutch", dir: "ltr", flag: "nl" },
  { id: "pl", name: "Polski", english: "Polish", dir: "ltr", flag: "pl" },
  { id: "pt", name: "Português (Portugal)", english: "Portuguese (Portugal)", dir: "ltr", flag: "pt" },
  { id: "ro", name: "Română", english: "Romanian", dir: "ltr", flag: "ro" },
  { id: "ru", name: "Русский", english: "Russian", dir: "ltr", flag: "ru" },
  { id: "si", name: "සිංහල", english: "Sinhala", dir: "ltr", flag: "lk" },
  { id: "sk", name: "Slovenčina", english: "Slovak", dir: "ltr", flag: "sk" },
  { id: "sl", name: "Slovenščina", english: "Slovenian", dir: "ltr", flag: "si" },
  { id: "sq", name: "Shqip", english: "Albanian", dir: "ltr", flag: "al" },
  { id: "sr", name: "Српски", english: "Serbian", dir: "ltr", flag: "rs" },
  { id: "sv", name: "Svenska", english: "Swedish", dir: "ltr", flag: "se" },
  { id: "sw", name: "Kiswahili", english: "Swahili", dir: "ltr", flag: null },
  { id: "ta", name: "தமிழ்", english: "Tamil", dir: "ltr", flag: null },
  { id: "th", name: "ไทย", english: "Thai", dir: "ltr", flag: "th" },
  { id: "tr", name: "Türkçe", english: "Turkish", dir: "ltr", flag: "tr" },
  { id: "uk", name: "Українська", english: "Ukrainian", dir: "ltr", flag: "ua" },
  { id: "ur", name: "اردو", english: "Urdu", dir: "rtl", flag: "pk" },
  { id: "uz", name: "O‘zbek", english: "Uzbek", dir: "ltr", flag: "uz" },
  { id: "vi", name: "Tiếng Việt", english: "Vietnamese", dir: "ltr", flag: "vn" },
  { id: "zh-Hans", name: "简体中文", english: "Chinese (Simplified)", dir: "ltr", flag: "cn" },
  { id: "zh-Hant", name: "繁體中文", english: "Chinese (Traditional)", dir: "ltr", flag: "tw" },
];

/** Flag codes: a country's (`us`) or a region's (`gb-wls`), one file each in the kit's flags. */
export const FLAG_CODES: readonly string[] = `
  ac ad ae af ag ai al am an ao aq ar as at au au-act au-nsw au-nt au-qld au-sa au-tas au-vic au-wa aw ax az ba bb
  bd be bf bg bh bi bj bl bm bn bo bq bq-bo bq-sa bq-se br bs bt bv bw by bz ca ca-bc ca-qc cc cd cf cg ch ch-gr ci
  ck cl cm cn cn-hk cn-xj cn-xz co cp cq cr cu cv cw cx cy cz de dg dj dk dm do dz ea ec ee eg eh er es es-ar es-ce
  es-cn es-ct es-ga es-ib es-ml es-pv es-vc et et-af et-am et-be et-ga et-ha et-or et-si et-sn et-so et-sw et-ti eu
  fi fj fk fm fo fr fr-bre fr-cp fx ga gb gb-con gb-eng gb-nir gb-ork gb-sct gb-wls gd ge ge-ab gf gg gh gi gl gm
  gn gp gq gr gs gt gu gw gy hk hm hn hr ht hu ic id id-jb id-jt ie il im in in-as in-gj in-ka in-mn in-mz in-or
  in-tg in-tn io iq iq-kr ir is it je jm jo jp ke kg kh ki km kn kp kr kw ky kz la lb lc li lk lr ls lt lu lv ly ma
  mc md me mf mg mh mk ml mm mn mo mp mq mq-old mr ms mt mu mv mw mx my mz na nc ne nf ng ni nl nl-fr no np nr nu
  nz om pa pe pf pg ph pk pk-jk pk-sd pl pm pn pr ps pt pw py qa re ro rs ru ru-ba ru-ce ru-cu ru-da ru-dpr ru-ko
  ru-lpr ru-ta ru-ud rw sa sb sc sd se sg sh sh-ac sh-hl sh-ta si sj sk sl sm sn so sr ss st su sv sx sy sz ta tc
  td tf tg th tj tk tl tm tn to tr tt tv tw tz ua ua-bpr ua-kpr ug uk um un us us-ak us-al us-ar us-as us-az us-ca
  us-co us-dc us-fl us-ga us-gu us-hi us-in us-md us-mn us-mo us-mp us-ms us-nc us-nm us-or us-pr us-ri us-sc us-tn
  us-tx us-um us-vi us-wa us-wi us-wy uy uz va vc ve vg vi vn vu wf ws xk xx ye yt yu za zm zw
`.trim().split(/\s+/);
