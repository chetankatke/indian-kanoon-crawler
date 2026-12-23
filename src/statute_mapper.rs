//! Bidirectional IPC/CrPC/IEA <-> BNS/BNSS/BSA statutory cross-mapper
//! for cross-era Indian criminal law search expansion and case briefing.

use regex::Regex;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fmt;
use std::sync::OnceLock;

/// Canonical statutory codes covered by the 2023/2024 Indian criminal law overhaul.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum StatuteCode {
    Ipc,
    Bns,
    Crpc,
    Bnss,
    Iea,
    Bsa,
}

impl StatuteCode {
    pub fn short_name(self) -> &'static str {
        match self {
            StatuteCode::Ipc => "IPC",
            StatuteCode::Bns => "BNS",
            StatuteCode::Crpc => "CrPC",
            StatuteCode::Bnss => "BNSS",
            StatuteCode::Iea => "IEA",
            StatuteCode::Bsa => "BSA",
        }
    }

    pub fn full_name(self) -> &'static str {
        match self {
            StatuteCode::Ipc => "Indian Penal Code, 1860",
            StatuteCode::Bns => "Bharatiya Nyaya Sanhita, 2023",
            StatuteCode::Crpc => "Code of Criminal Procedure, 1973",
            StatuteCode::Bnss => "Bharatiya Nagarik Suraksha Sanhita, 2023",
            StatuteCode::Iea => "Indian Evidence Act, 1872",
            StatuteCode::Bsa => "Bharatiya Sakshya Adhiniyam, 2023",
        }
    }

    pub fn parse_alias(raw: &str) -> Option<Self> {
        let norm = raw
            .to_lowercase()
            .chars()
            .filter(|c| c.is_alphanumeric() || c.is_whitespace())
            .collect::<String>();
        let norm = norm.split_whitespace().collect::<Vec<_>>().join(" ");
        match norm.as_str() {
            "ipc" | "indian penal code" | "penal code" => Some(StatuteCode::Ipc),
            "bns" | "bharatiya nyaya sanhita" | "bhartiya nyaya sanhita" => Some(StatuteCode::Bns),
            "crpc" | "cr pc" | "code of criminal procedure" | "criminal procedure code" => {
                Some(StatuteCode::Crpc)
            }
            "bnss"
            | "bharatiya nagarik suraksha sanhita"
            | "bhartiya nagarik suraksha sanhita" => Some(StatuteCode::Bnss),
            "iea" | "indian evidence act" | "evidence act" => Some(StatuteCode::Iea),
            "bsa" | "bharatiya sakshya adhiniyam" | "bhartiya sakshya adhiniyam" => {
                Some(StatuteCode::Bsa)
            }
            _ => None,
        }
    }
}

impl fmt::Display for StatuteCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.short_name())
    }
}

/// Static correspondence between a legacy statute provision and its 2023 equivalent.
#[derive(Debug, Clone, Copy, Serialize)]
pub struct StatuteMapping {
    pub old_code: StatuteCode,
    pub old_section: &'static str,
    pub new_code: StatuteCode,
    pub new_section: &'static str,
    pub title: &'static str,
    pub notes: &'static str,
}

impl StatuteMapping {
    pub fn display_pair(&self) -> String {
        format!(
            "{} Section {} <-> {} Section {} ({})",
            self.old_code.short_name(),
            self.old_section,
            self.new_code.short_name(),
            self.new_section,
            self.title
        )
    }

    pub fn canonical_id(&self) -> String {
        format!(
            "statute:{}_{}_{}_{}",
            self.old_code.short_name().to_lowercase(),
            self.old_section.to_lowercase(),
            self.new_code.short_name().to_lowercase(),
            self.new_section.to_lowercase()
        )
    }
}

/// A matched statute reference with its resolved mapping.
#[derive(Debug, Clone, Serialize)]
pub struct MatchedStatute {
    pub query_code: StatuteCode,
    pub query_section: String,
    pub equivalent_code: StatuteCode,
    pub equivalent_section: String,
    pub title: String,
    pub notes: String,
    pub canonical_id: String,
}

/// Result of expanding a search query across IPC/CrPC/IEA and BNS/BNSS/BSA.
#[derive(Debug, Clone, Serialize)]
pub struct ExpandedSearchQuery {
    pub original_query: String,
    pub fts_query: String,
    pub applied_mappings: Vec<MatchedStatute>,
}

const STATUTE_MAPPINGS: &[StatuteMapping] = &[
    // ==================== IPC <-> BNS ====================
    StatuteMapping { old_code: StatuteCode::Ipc, old_section: "34", new_code: StatuteCode::Bns, new_section: "3(5)", title: "Acts done by several persons in furtherance of common intention", notes: "Moved under General Explanations in BNS" },
    StatuteMapping { old_code: StatuteCode::Ipc, old_section: "107", new_code: StatuteCode::Bns, new_section: "45", title: "Abetment of a thing", notes: "" },
    StatuteMapping { old_code: StatuteCode::Ipc, old_section: "109", new_code: StatuteCode::Bns, new_section: "49", title: "Punishment of abetment if act abetted is committed", notes: "" },
    StatuteMapping { old_code: StatuteCode::Ipc, old_section: "120A", new_code: StatuteCode::Bns, new_section: "61(1)", title: "Definition of criminal conspiracy", notes: "" },
    StatuteMapping { old_code: StatuteCode::Ipc, old_section: "120B", new_code: StatuteCode::Bns, new_section: "61(2)", title: "Punishment of criminal conspiracy", notes: "" },
    StatuteMapping { old_code: StatuteCode::Ipc, old_section: "141", new_code: StatuteCode::Bns, new_section: "189(1)", title: "Unlawful assembly", notes: "" },
    StatuteMapping { old_code: StatuteCode::Ipc, old_section: "143", new_code: StatuteCode::Bns, new_section: "189(2)", title: "Punishment for unlawful assembly", notes: "" },
    StatuteMapping { old_code: StatuteCode::Ipc, old_section: "147", new_code: StatuteCode::Bns, new_section: "191(2)", title: "Punishment for rioting", notes: "" },
    StatuteMapping { old_code: StatuteCode::Ipc, old_section: "148", new_code: StatuteCode::Bns, new_section: "191(3)", title: "Rioting, armed with deadly weapon", notes: "" },
    StatuteMapping { old_code: StatuteCode::Ipc, old_section: "149", new_code: StatuteCode::Bns, new_section: "190", title: "Every member of unlawful assembly guilty of offence committed in prosecution of common object", notes: "" },
    StatuteMapping { old_code: StatuteCode::Ipc, old_section: "153A", new_code: StatuteCode::Bns, new_section: "196", title: "Promoting enmity between different groups", notes: "Includes electronic communication" },
    StatuteMapping { old_code: StatuteCode::Ipc, old_section: "186", new_code: StatuteCode::Bns, new_section: "221", title: "Obstructing public servant in discharge of public functions", notes: "" },
    StatuteMapping { old_code: StatuteCode::Ipc, old_section: "188", new_code: StatuteCode::Bns, new_section: "223", title: "Disobedience to order duly promulgated by public servant", notes: "Fine slabs revised" },
    StatuteMapping { old_code: StatuteCode::Ipc, old_section: "191", new_code: StatuteCode::Bns, new_section: "227", title: "Giving false evidence", notes: "" },
    StatuteMapping { old_code: StatuteCode::Ipc, old_section: "193", new_code: StatuteCode::Bns, new_section: "229", title: "Punishment for false evidence", notes: "" },
    StatuteMapping { old_code: StatuteCode::Ipc, old_section: "201", new_code: StatuteCode::Bns, new_section: "238", title: "Causing disappearance of evidence of offence", notes: "" },
    StatuteMapping { old_code: StatuteCode::Ipc, old_section: "279", new_code: StatuteCode::Bns, new_section: "281", title: "Rash driving or riding on a public way", notes: "" },
    StatuteMapping { old_code: StatuteCode::Ipc, old_section: "295A", new_code: StatuteCode::Bns, new_section: "299", title: "Deliberate and malicious acts intended to outrage religious feelings", notes: "" },
    StatuteMapping { old_code: StatuteCode::Ipc, old_section: "299", new_code: StatuteCode::Bns, new_section: "100", title: "Culpable homicide", notes: "" },
    StatuteMapping { old_code: StatuteCode::Ipc, old_section: "300", new_code: StatuteCode::Bns, new_section: "101", title: "Murder", notes: "" },
    StatuteMapping { old_code: StatuteCode::Ipc, old_section: "302", new_code: StatuteCode::Bns, new_section: "103(1)", title: "Punishment for murder", notes: "BNS 103(2) adds mob lynching" },
    StatuteMapping { old_code: StatuteCode::Ipc, old_section: "304", new_code: StatuteCode::Bns, new_section: "105", title: "Punishment for culpable homicide not amounting to murder", notes: "" },
    StatuteMapping { old_code: StatuteCode::Ipc, old_section: "304A", new_code: StatuteCode::Bns, new_section: "106(1)", title: "Causing death by negligence", notes: "Enhanced imprisonment up to 5 years" },
    StatuteMapping { old_code: StatuteCode::Ipc, old_section: "304B", new_code: StatuteCode::Bns, new_section: "80", title: "Dowry death", notes: "" },
    StatuteMapping { old_code: StatuteCode::Ipc, old_section: "306", new_code: StatuteCode::Bns, new_section: "108", title: "Abetment of suicide", notes: "" },
    StatuteMapping { old_code: StatuteCode::Ipc, old_section: "307", new_code: StatuteCode::Bns, new_section: "109", title: "Attempt to murder", notes: "" },
    StatuteMapping { old_code: StatuteCode::Ipc, old_section: "308", new_code: StatuteCode::Bns, new_section: "110", title: "Attempt to commit culpable homicide", notes: "" },
    StatuteMapping { old_code: StatuteCode::Ipc, old_section: "323", new_code: StatuteCode::Bns, new_section: "115(2)", title: "Punishment for voluntarily causing hurt", notes: "" },
    StatuteMapping { old_code: StatuteCode::Ipc, old_section: "324", new_code: StatuteCode::Bns, new_section: "118(1)", title: "Voluntarily causing hurt by dangerous weapons or means", notes: "" },
    StatuteMapping { old_code: StatuteCode::Ipc, old_section: "325", new_code: StatuteCode::Bns, new_section: "117(2)", title: "Punishment for voluntarily causing grievous hurt", notes: "" },
    StatuteMapping { old_code: StatuteCode::Ipc, old_section: "326", new_code: StatuteCode::Bns, new_section: "118(2)", title: "Voluntarily causing grievous hurt by dangerous weapons or means", notes: "" },
    StatuteMapping { old_code: StatuteCode::Ipc, old_section: "341", new_code: StatuteCode::Bns, new_section: "126(2)", title: "Punishment for wrongful restraint", notes: "" },
    StatuteMapping { old_code: StatuteCode::Ipc, old_section: "342", new_code: StatuteCode::Bns, new_section: "127(2)", title: "Punishment for wrongful confinement", notes: "" },
    StatuteMapping { old_code: StatuteCode::Ipc, old_section: "354", new_code: StatuteCode::Bns, new_section: "74", title: "Assault or criminal force to woman with intent to outrage modesty", notes: "" },
    StatuteMapping { old_code: StatuteCode::Ipc, old_section: "354A", new_code: StatuteCode::Bns, new_section: "75", title: "Sexual harassment", notes: "" },
    StatuteMapping { old_code: StatuteCode::Ipc, old_section: "354B", new_code: StatuteCode::Bns, new_section: "76", title: "Assault with intent to disrobe", notes: "" },
    StatuteMapping { old_code: StatuteCode::Ipc, old_section: "354C", new_code: StatuteCode::Bns, new_section: "77", title: "Voyeurism", notes: "" },
    StatuteMapping { old_code: StatuteCode::Ipc, old_section: "354D", new_code: StatuteCode::Bns, new_section: "78", title: "Stalking", notes: "" },
    StatuteMapping { old_code: StatuteCode::Ipc, old_section: "363", new_code: StatuteCode::Bns, new_section: "137(2)", title: "Punishment for kidnapping", notes: "" },
    StatuteMapping { old_code: StatuteCode::Ipc, old_section: "364A", new_code: StatuteCode::Bns, new_section: "140(2)", title: "Kidnapping for ransom", notes: "" },
    StatuteMapping { old_code: StatuteCode::Ipc, old_section: "375", new_code: StatuteCode::Bns, new_section: "63", title: "Rape", notes: "Age of exception updated to 18" },
    StatuteMapping { old_code: StatuteCode::Ipc, old_section: "376", new_code: StatuteCode::Bns, new_section: "64", title: "Punishment for rape", notes: "" },
    StatuteMapping { old_code: StatuteCode::Ipc, old_section: "378", new_code: StatuteCode::Bns, new_section: "303(1)", title: "Theft", notes: "" },
    StatuteMapping { old_code: StatuteCode::Ipc, old_section: "379", new_code: StatuteCode::Bns, new_section: "303(2)", title: "Punishment for theft", notes: "Community service option for small value theft" },
    StatuteMapping { old_code: StatuteCode::Ipc, old_section: "383", new_code: StatuteCode::Bns, new_section: "308(1)", title: "Extortion", notes: "" },
    StatuteMapping { old_code: StatuteCode::Ipc, old_section: "384", new_code: StatuteCode::Bns, new_section: "308(2)", title: "Punishment for extortion", notes: "" },
    StatuteMapping { old_code: StatuteCode::Ipc, old_section: "390", new_code: StatuteCode::Bns, new_section: "309(1)", title: "Robbery", notes: "" },
    StatuteMapping { old_code: StatuteCode::Ipc, old_section: "392", new_code: StatuteCode::Bns, new_section: "309(4)", title: "Punishment for robbery", notes: "" },
    StatuteMapping { old_code: StatuteCode::Ipc, old_section: "395", new_code: StatuteCode::Bns, new_section: "310(2)", title: "Punishment for dacoity", notes: "" },
    StatuteMapping { old_code: StatuteCode::Ipc, old_section: "405", new_code: StatuteCode::Bns, new_section: "316(1)", title: "Criminal breach of trust", notes: "" },
    StatuteMapping { old_code: StatuteCode::Ipc, old_section: "406", new_code: StatuteCode::Bns, new_section: "316(2)", title: "Punishment for criminal breach of trust", notes: "Max imprisonment raised to 5 years" },
    StatuteMapping { old_code: StatuteCode::Ipc, old_section: "409", new_code: StatuteCode::Bns, new_section: "316(5)", title: "Criminal breach of trust by public servant, banker, merchant or agent", notes: "" },
    StatuteMapping { old_code: StatuteCode::Ipc, old_section: "411", new_code: StatuteCode::Bns, new_section: "317(2)", title: "Dishonestly receiving stolen property", notes: "" },
    StatuteMapping { old_code: StatuteCode::Ipc, old_section: "415", new_code: StatuteCode::Bns, new_section: "318(1)", title: "Cheating", notes: "" },
    StatuteMapping { old_code: StatuteCode::Ipc, old_section: "417", new_code: StatuteCode::Bns, new_section: "318(2)", title: "Punishment for cheating", notes: "Max imprisonment raised to 3 years" },
    StatuteMapping { old_code: StatuteCode::Ipc, old_section: "420", new_code: StatuteCode::Bns, new_section: "318(4)", title: "Cheating and dishonestly inducing delivery of property", notes: "" },
    StatuteMapping { old_code: StatuteCode::Ipc, old_section: "441", new_code: StatuteCode::Bns, new_section: "329(1)", title: "Criminal trespass", notes: "" },
    StatuteMapping { old_code: StatuteCode::Ipc, old_section: "447", new_code: StatuteCode::Bns, new_section: "329(3)", title: "Punishment for criminal trespass", notes: "" },
    StatuteMapping { old_code: StatuteCode::Ipc, old_section: "463", new_code: StatuteCode::Bns, new_section: "336(1)", title: "Forgery", notes: "" },
    StatuteMapping { old_code: StatuteCode::Ipc, old_section: "465", new_code: StatuteCode::Bns, new_section: "336(2)", title: "Punishment for forgery", notes: "" },
    StatuteMapping { old_code: StatuteCode::Ipc, old_section: "467", new_code: StatuteCode::Bns, new_section: "338", title: "Forgery of valuable security, will, etc.", notes: "" },
    StatuteMapping { old_code: StatuteCode::Ipc, old_section: "468", new_code: StatuteCode::Bns, new_section: "336(3)", title: "Forgery for purpose of cheating", notes: "" },
    StatuteMapping { old_code: StatuteCode::Ipc, old_section: "471", new_code: StatuteCode::Bns, new_section: "340(2)", title: "Using as genuine a forged document or electronic record", notes: "" },
    StatuteMapping { old_code: StatuteCode::Ipc, old_section: "498A", new_code: StatuteCode::Bns, new_section: "85", title: "Cruelty by husband or relatives of husband", notes: "Cruelty defined in BNS 86" },
    StatuteMapping { old_code: StatuteCode::Ipc, old_section: "499", new_code: StatuteCode::Bns, new_section: "356(1)", title: "Defamation", notes: "" },
    StatuteMapping { old_code: StatuteCode::Ipc, old_section: "500", new_code: StatuteCode::Bns, new_section: "356(2)", title: "Punishment for defamation", notes: "Adds community service" },
    StatuteMapping { old_code: StatuteCode::Ipc, old_section: "503", new_code: StatuteCode::Bns, new_section: "351(1)", title: "Criminal intimidation", notes: "" },
    StatuteMapping { old_code: StatuteCode::Ipc, old_section: "506", new_code: StatuteCode::Bns, new_section: "351(2)", title: "Punishment for criminal intimidation", notes: "" },
    StatuteMapping { old_code: StatuteCode::Ipc, old_section: "509", new_code: StatuteCode::Bns, new_section: "79", title: "Word, gesture or act intended to insult modesty of a woman", notes: "" },
    StatuteMapping { old_code: StatuteCode::Ipc, old_section: "511", new_code: StatuteCode::Bns, new_section: "62", title: "Punishment for attempting to commit offences", notes: "" },

    // ==================== CrPC <-> BNSS ====================
    StatuteMapping { old_code: StatuteCode::Crpc, old_section: "2(d)", new_code: StatuteCode::Bnss, new_section: "2(1)(h)", title: "Definition of complaint", notes: "" },
    StatuteMapping { old_code: StatuteCode::Crpc, old_section: "41", new_code: StatuteCode::Bnss, new_section: "35", title: "When police may arrest without warrant", notes: "Includes prior DSP permission safeguard for elderly/infirm" },
    StatuteMapping { old_code: StatuteCode::Crpc, old_section: "41A", new_code: StatuteCode::Bnss, new_section: "35(3)", title: "Notice of appearance before police officer", notes: "Merged into BNSS Section 35(3)" },
    StatuteMapping { old_code: StatuteCode::Crpc, old_section: "57", new_code: StatuteCode::Bnss, new_section: "58", title: "Person arrested not to be detained more than twenty-four hours", notes: "" },
    StatuteMapping { old_code: StatuteCode::Crpc, old_section: "82", new_code: StatuteCode::Bnss, new_section: "84", title: "Proclamation for person absconding", notes: "" },
    StatuteMapping { old_code: StatuteCode::Crpc, old_section: "83", new_code: StatuteCode::Bnss, new_section: "85", title: "Attachment of property of person absconding", notes: "" },
    StatuteMapping { old_code: StatuteCode::Crpc, old_section: "91", new_code: StatuteCode::Bnss, new_section: "94", title: "Summons to produce document or other thing", notes: "Includes electronic communication" },
    StatuteMapping { old_code: StatuteCode::Crpc, old_section: "102", new_code: StatuteCode::Bnss, new_section: "106", title: "Power of police officer to seize certain property", notes: "" },
    StatuteMapping { old_code: StatuteCode::Crpc, old_section: "125", new_code: StatuteCode::Bnss, new_section: "144", title: "Order for maintenance of wives, children and parents", notes: "" },
    StatuteMapping { old_code: StatuteCode::Crpc, old_section: "144", new_code: StatuteCode::Bnss, new_section: "163", title: "Power to issue order in urgent cases of nuisance or apprehended danger", notes: "" },
    StatuteMapping { old_code: StatuteCode::Crpc, old_section: "154", new_code: StatuteCode::Bnss, new_section: "173", title: "Information in cognizable cases (FIR)", notes: "Codifies Zero FIR and e-FIR" },
    StatuteMapping { old_code: StatuteCode::Crpc, old_section: "156", new_code: StatuteCode::Bnss, new_section: "175", title: "Police officer's power to investigate cognizable case", notes: "" },
    StatuteMapping { old_code: StatuteCode::Crpc, old_section: "156(3)", new_code: StatuteCode::Bnss, new_section: "175(3)", title: "Magistrate ordering investigation", notes: "Requires affidavit and prior SP consideration" },
    StatuteMapping { old_code: StatuteCode::Crpc, old_section: "161", new_code: StatuteCode::Bnss, new_section: "180", title: "Examination of witnesses by police", notes: "Audio-video recording allowed" },
    StatuteMapping { old_code: StatuteCode::Crpc, old_section: "164", new_code: StatuteCode::Bnss, new_section: "183", title: "Recording of confessions and statements", notes: "Audio-video recording mandatory in specified offences" },
    StatuteMapping { old_code: StatuteCode::Crpc, old_section: "167", new_code: StatuteCode::Bnss, new_section: "187", title: "Procedure when investigation cannot be completed in 24 hours (Remand / Default Bail)", notes: "Staggered police custody window introduced" },
    StatuteMapping { old_code: StatuteCode::Crpc, old_section: "172", new_code: StatuteCode::Bnss, new_section: "192", title: "Diary of proceedings in investigation", notes: "" },
    StatuteMapping { old_code: StatuteCode::Crpc, old_section: "173", new_code: StatuteCode::Bnss, new_section: "193", title: "Report of police officer on completion of investigation (Chargesheet)", notes: "90-day victim update & electronic filing" },
    StatuteMapping { old_code: StatuteCode::Crpc, old_section: "174", new_code: StatuteCode::Bnss, new_section: "194", title: "Police to enquire and report on suicide, etc.", notes: "" },
    StatuteMapping { old_code: StatuteCode::Crpc, old_section: "190", new_code: StatuteCode::Bnss, new_section: "210", title: "Cognizance of offences by Magistrates", notes: "" },
    StatuteMapping { old_code: StatuteCode::Crpc, old_section: "195", new_code: StatuteCode::Bnss, new_section: "215", title: "Prosecution for contempt of lawful authority of public servants", notes: "" },
    StatuteMapping { old_code: StatuteCode::Crpc, old_section: "197", new_code: StatuteCode::Bnss, new_section: "218", title: "Prosecution of Judges and public servants (Sanction)", notes: "120-day deemed sanction timeline" },
    StatuteMapping { old_code: StatuteCode::Crpc, old_section: "200", new_code: StatuteCode::Bnss, new_section: "223", title: "Examination of complainant", notes: "Accused right to be heard before cognizance" },
    StatuteMapping { old_code: StatuteCode::Crpc, old_section: "202", new_code: StatuteCode::Bnss, new_section: "225", title: "Postponement of issue of process", notes: "" },
    StatuteMapping { old_code: StatuteCode::Crpc, old_section: "204", new_code: StatuteCode::Bnss, new_section: "227", title: "Issue of process", notes: "" },
    StatuteMapping { old_code: StatuteCode::Crpc, old_section: "207", new_code: StatuteCode::Bnss, new_section: "230", title: "Supply to accused of copy of police report and documents", notes: "14-day timeline; electronic supply permitted" },
    StatuteMapping { old_code: StatuteCode::Crpc, old_section: "227", new_code: StatuteCode::Bnss, new_section: "250", title: "Discharge (Sessions trial)", notes: "60-day timeline for discharge application" },
    StatuteMapping { old_code: StatuteCode::Crpc, old_section: "228", new_code: StatuteCode::Bnss, new_section: "251", title: "Framing of charge (Sessions trial)", notes: "" },
    StatuteMapping { old_code: StatuteCode::Crpc, old_section: "239", new_code: StatuteCode::Bnss, new_section: "262", title: "When accused shall be discharged (Warrant trial)", notes: "" },
    StatuteMapping { old_code: StatuteCode::Crpc, old_section: "240", new_code: StatuteCode::Bnss, new_section: "263", title: "Framing of charge (Warrant trial)", notes: "" },
    StatuteMapping { old_code: StatuteCode::Crpc, old_section: "309", new_code: StatuteCode::Bnss, new_section: "346", title: "Power to postpone or adjourn proceedings", notes: "Limits adjournments to 2" },
    StatuteMapping { old_code: StatuteCode::Crpc, old_section: "311", new_code: StatuteCode::Bnss, new_section: "348", title: "Power to summon material witness or examine person present", notes: "" },
    StatuteMapping { old_code: StatuteCode::Crpc, old_section: "313", new_code: StatuteCode::Bnss, new_section: "351", title: "Power to examine the accused", notes: "" },
    StatuteMapping { old_code: StatuteCode::Crpc, old_section: "319", new_code: StatuteCode::Bnss, new_section: "358", title: "Power to proceed against other persons appearing to be guilty of offence", notes: "" },
    StatuteMapping { old_code: StatuteCode::Crpc, old_section: "320", new_code: StatuteCode::Bnss, new_section: "359", title: "Compounding of offences", notes: "" },
    StatuteMapping { old_code: StatuteCode::Crpc, old_section: "357A", new_code: StatuteCode::Bnss, new_section: "396", title: "Victim compensation scheme", notes: "" },
    StatuteMapping { old_code: StatuteCode::Crpc, old_section: "374", new_code: StatuteCode::Bnss, new_section: "415", title: "Appeals from convictions", notes: "" },
    StatuteMapping { old_code: StatuteCode::Crpc, old_section: "378", new_code: StatuteCode::Bnss, new_section: "419", title: "Appeal in case of acquittal", notes: "" },
    StatuteMapping { old_code: StatuteCode::Crpc, old_section: "389", new_code: StatuteCode::Bnss, new_section: "430", title: "Suspension of sentence pending appeal; release on bail", notes: "" },
    StatuteMapping { old_code: StatuteCode::Crpc, old_section: "397", new_code: StatuteCode::Bnss, new_section: "438", title: "Calling for records to exercise powers of revision", notes: "" },
    StatuteMapping { old_code: StatuteCode::Crpc, old_section: "401", new_code: StatuteCode::Bnss, new_section: "442", title: "High Court's powers of revision", notes: "" },
    StatuteMapping { old_code: StatuteCode::Crpc, old_section: "436", new_code: StatuteCode::Bnss, new_section: "478", title: "In what cases bail to be taken (Bailable offences)", notes: "" },
    StatuteMapping { old_code: StatuteCode::Crpc, old_section: "437", new_code: StatuteCode::Bnss, new_section: "480", title: "When bail may be taken in case of non-bailable offence", notes: "" },
    StatuteMapping { old_code: StatuteCode::Crpc, old_section: "438", new_code: StatuteCode::Bnss, new_section: "482", title: "Direction for grant of bail to person apprehending arrest (Anticipatory bail)", notes: "Factors streamlined" },
    StatuteMapping { old_code: StatuteCode::Crpc, old_section: "439", new_code: StatuteCode::Bnss, new_section: "483", title: "Special powers of High Court or Court of Session regarding bail", notes: "" },
    StatuteMapping { old_code: StatuteCode::Crpc, old_section: "468", new_code: StatuteCode::Bnss, new_section: "514", title: "Bar to taking cognizance after lapse of period of limitation", notes: "" },
    StatuteMapping { old_code: StatuteCode::Crpc, old_section: "482", new_code: StatuteCode::Bnss, new_section: "528", title: "Saving of inherent powers of High Court (Quashing)", notes: "" },

    // ==================== IEA <-> BSA ====================
    StatuteMapping { old_code: StatuteCode::Iea, old_section: "3", new_code: StatuteCode::Bsa, new_section: "2(1)", title: "Interpretation clause (Evidence, Document includes electronic records)", notes: "" },
    StatuteMapping { old_code: StatuteCode::Iea, old_section: "5", new_code: StatuteCode::Bsa, new_section: "3", title: "Evidence may be given of facts in issue and relevant facts", notes: "" },
    StatuteMapping { old_code: StatuteCode::Iea, old_section: "6", new_code: StatuteCode::Bsa, new_section: "4", title: "Relevancy of facts forming part of same transaction (Res gestae)", notes: "" },
    StatuteMapping { old_code: StatuteCode::Iea, old_section: "8", new_code: StatuteCode::Bsa, new_section: "6", title: "Motive, preparation and previous or subsequent conduct", notes: "" },
    StatuteMapping { old_code: StatuteCode::Iea, old_section: "9", new_code: StatuteCode::Bsa, new_section: "7", title: "Facts necessary to explain or introduce relevant facts (TIP)", notes: "" },
    StatuteMapping { old_code: StatuteCode::Iea, old_section: "10", new_code: StatuteCode::Bsa, new_section: "8", title: "Things said or done by conspirator in reference to common design", notes: "" },
    StatuteMapping { old_code: StatuteCode::Iea, old_section: "11", new_code: StatuteCode::Bsa, new_section: "9", title: "When facts not otherwise relevant become relevant (Alibi)", notes: "" },
    StatuteMapping { old_code: StatuteCode::Iea, old_section: "14", new_code: StatuteCode::Bsa, new_section: "12", title: "Facts showing existence of state of mind, or of body or bodily feeling", notes: "" },
    StatuteMapping { old_code: StatuteCode::Iea, old_section: "17", new_code: StatuteCode::Bsa, new_section: "15", title: "Admission defined", notes: "" },
    StatuteMapping { old_code: StatuteCode::Iea, old_section: "21", new_code: StatuteCode::Bsa, new_section: "19", title: "Proof of admissions against persons making them", notes: "" },
    StatuteMapping { old_code: StatuteCode::Iea, old_section: "24", new_code: StatuteCode::Bsa, new_section: "22", title: "Confession caused by inducement, threat, coercion or promise", notes: "Adds coercion" },
    StatuteMapping { old_code: StatuteCode::Iea, old_section: "25", new_code: StatuteCode::Bsa, new_section: "23(1)", title: "Confession to police officer", notes: "" },
    StatuteMapping { old_code: StatuteCode::Iea, old_section: "26", new_code: StatuteCode::Bsa, new_section: "23(2)", title: "Confession by accused while in custody of police", notes: "" },
    StatuteMapping { old_code: StatuteCode::Iea, old_section: "27", new_code: StatuteCode::Bsa, new_section: "23(2)", title: "How much of information received from accused may be proved (Discovery statement)", notes: "Proviso incorporates Section 27 IEA" },
    StatuteMapping { old_code: StatuteCode::Iea, old_section: "30", new_code: StatuteCode::Bsa, new_section: "24", title: "Consideration of proved confession affecting person making it and others jointly under trial", notes: "" },
    StatuteMapping { old_code: StatuteCode::Iea, old_section: "32", new_code: StatuteCode::Bsa, new_section: "26", title: "Cases in which statement of relevant fact by person dead or cannot be found (Dying declaration)", notes: "" },
    StatuteMapping { old_code: StatuteCode::Iea, old_section: "34", new_code: StatuteCode::Bsa, new_section: "28", title: "Entries in books of account", notes: "Includes electronic form" },
    StatuteMapping { old_code: StatuteCode::Iea, old_section: "35", new_code: StatuteCode::Bsa, new_section: "29", title: "Relevancy of entry in public record or electronic record", notes: "" },
    StatuteMapping { old_code: StatuteCode::Iea, old_section: "45", new_code: StatuteCode::Bsa, new_section: "39", title: "Opinions of experts", notes: "Includes examiner of electronic evidence" },
    StatuteMapping { old_code: StatuteCode::Iea, old_section: "47", new_code: StatuteCode::Bsa, new_section: "41", title: "Opinion as to handwriting and signature", notes: "" },
    StatuteMapping { old_code: StatuteCode::Iea, old_section: "59", new_code: StatuteCode::Bsa, new_section: "54", title: "Proof of facts by oral evidence", notes: "" },
    StatuteMapping { old_code: StatuteCode::Iea, old_section: "60", new_code: StatuteCode::Bsa, new_section: "55", title: "Oral evidence must be direct", notes: "" },
    StatuteMapping { old_code: StatuteCode::Iea, old_section: "61", new_code: StatuteCode::Bsa, new_section: "56", title: "Proof of contents of documents", notes: "" },
    StatuteMapping { old_code: StatuteCode::Iea, old_section: "62", new_code: StatuteCode::Bsa, new_section: "57", title: "Primary evidence", notes: "Expands primary evidence to stored electronic/digital records" },
    StatuteMapping { old_code: StatuteCode::Iea, old_section: "63", new_code: StatuteCode::Bsa, new_section: "58", title: "Secondary evidence", notes: "" },
    StatuteMapping { old_code: StatuteCode::Iea, old_section: "65", new_code: StatuteCode::Bsa, new_section: "60", title: "Cases in which secondary evidence relating to documents may be given", notes: "" },
    StatuteMapping { old_code: StatuteCode::Iea, old_section: "65A", new_code: StatuteCode::Bsa, new_section: "62", title: "Special provisions as to evidence relating to electronic record", notes: "" },
    StatuteMapping { old_code: StatuteCode::Iea, old_section: "65B", new_code: StatuteCode::Bsa, new_section: "63", title: "Admissibility of electronic records (Certificate)", notes: "Adds hash value & expert certification format in Schedule" },
    StatuteMapping { old_code: StatuteCode::Iea, old_section: "74", new_code: StatuteCode::Bsa, new_section: "74", title: "Public documents", notes: "" },
    StatuteMapping { old_code: StatuteCode::Iea, old_section: "91", new_code: StatuteCode::Bsa, new_section: "94", title: "Evidence of terms of contracts, grants and other dispositions reduced to document", notes: "" },
    StatuteMapping { old_code: StatuteCode::Iea, old_section: "92", new_code: StatuteCode::Bsa, new_section: "95", title: "Exclusion of evidence of oral agreement", notes: "" },
    StatuteMapping { old_code: StatuteCode::Iea, old_section: "101", new_code: StatuteCode::Bsa, new_section: "104", title: "Burden of proof", notes: "" },
    StatuteMapping { old_code: StatuteCode::Iea, old_section: "102", new_code: StatuteCode::Bsa, new_section: "105", title: "On whom burden of proof lies", notes: "" },
    StatuteMapping { old_code: StatuteCode::Iea, old_section: "103", new_code: StatuteCode::Bsa, new_section: "106", title: "Burden of proof as to particular fact", notes: "" },
    StatuteMapping { old_code: StatuteCode::Iea, old_section: "106", new_code: StatuteCode::Bsa, new_section: "109", title: "Burden of proving fact especially within knowledge", notes: "" },
    StatuteMapping { old_code: StatuteCode::Iea, old_section: "112", new_code: StatuteCode::Bsa, new_section: "116", title: "Birth during marriage, conclusive proof of legitimacy", notes: "" },
    StatuteMapping { old_code: StatuteCode::Iea, old_section: "113A", new_code: StatuteCode::Bsa, new_section: "117", title: "Presumption as to abetment of suicide by a married woman", notes: "" },
    StatuteMapping { old_code: StatuteCode::Iea, old_section: "113B", new_code: StatuteCode::Bsa, new_section: "118", title: "Presumption as to dowry death", notes: "" },
    StatuteMapping { old_code: StatuteCode::Iea, old_section: "114", new_code: StatuteCode::Bsa, new_section: "119", title: "Court may presume existence of certain facts", notes: "" },
    StatuteMapping { old_code: StatuteCode::Iea, old_section: "114A", new_code: StatuteCode::Bsa, new_section: "120", title: "Presumption as to absence of consent in certain prosecution for rape", notes: "" },
    StatuteMapping { old_code: StatuteCode::Iea, old_section: "115", new_code: StatuteCode::Bsa, new_section: "121", title: "Estoppel", notes: "" },
    StatuteMapping { old_code: StatuteCode::Iea, old_section: "133", new_code: StatuteCode::Bsa, new_section: "138", title: "Accomplice", notes: "" },
    StatuteMapping { old_code: StatuteCode::Iea, old_section: "145", new_code: StatuteCode::Bsa, new_section: "148", title: "Cross-examination as to previous statements in writing", notes: "" },
    StatuteMapping { old_code: StatuteCode::Iea, old_section: "154", new_code: StatuteCode::Bsa, new_section: "157", title: "Question by party to his own witness (Hostile witness)", notes: "" },
    StatuteMapping { old_code: StatuteCode::Iea, old_section: "165", new_code: StatuteCode::Bsa, new_section: "168", title: "Judge's power to put questions or order production", notes: "" },
];

/// Return the entire static mapping table.
pub fn all_mappings() -> &'static [StatuteMapping] {
    STATUTE_MAPPINGS
}

/// Strip outer whitespace/punctuation and extract base section number (e.g. `"103(1)"` -> `"103"`).
fn base_section(sec: &str) -> &str {
    sec.split('(').next().unwrap_or(sec).trim()
}

fn section_matches(candidate: &str, query: &str) -> bool {
    let c = candidate.trim().to_lowercase();
    let q = query.trim().to_lowercase();
    if c == q {
        return true;
    }
    if !q.contains('(') && base_section(&c) == q {
        return true;
    }
    false
}

/// Bidirectional lookup for a specific statutory code and section number.
pub fn lookup(code: StatuteCode, section: &str) -> Vec<&'static StatuteMapping> {
    let norm = section.trim();
    if norm.is_empty() {
        return Vec::new();
    }
    let mut exact = Vec::new();
    let mut base = Vec::new();

    for m in STATUTE_MAPPINGS {
        let (match_exact, match_base) = if m.old_code == code {
            (
                m.old_section.eq_ignore_ascii_case(norm),
                section_matches(m.old_section, norm),
            )
        } else if m.new_code == code {
            (
                m.new_section.eq_ignore_ascii_case(norm),
                section_matches(m.new_section, norm),
            )
        } else {
            (false, false)
        };
        if match_exact {
            exact.push(m);
        } else if match_base {
            base.push(m);
        }
    }

    if !exact.is_empty() {
        exact
    } else {
        base
    }
}

fn to_matched(code: StatuteCode, mapping: &StatuteMapping) -> MatchedStatute {
    if mapping.old_code == code {
        MatchedStatute {
            query_code: mapping.old_code,
            query_section: mapping.old_section.to_string(),
            equivalent_code: mapping.new_code,
            equivalent_section: mapping.new_section.to_string(),
            title: mapping.title.to_string(),
            notes: mapping.notes.to_string(),
            canonical_id: mapping.canonical_id(),
        }
    } else {
        MatchedStatute {
            query_code: mapping.new_code,
            query_section: mapping.new_section.to_string(),
            equivalent_code: mapping.old_code,
            equivalent_section: mapping.old_section.to_string(),
            title: mapping.title.to_string(),
            notes: mapping.notes.to_string(),
            canonical_id: mapping.canonical_id(),
        }
    }
}

fn sec_after_code_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"(?i)\b(IPC|BNS|Cr\.?P\.?C\.?|BNSS|IEA|BSA)\s+(?:(?:section|sec\.?|s\.|u/s)\s*)?(\d+[A-Za-z]?(?:\([0-9a-zA-Z]+\))*)\b",
        )
        .expect("valid sec_after_code regex")
    })
}

fn sec_before_code_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"(?i)\b(?:section|sec\.?|s\.|u/s)\s*(\d+[A-Za-z]?(?:\([0-9a-zA-Z]+\))*)\s+(?:of\s+(?:the\s+)?)?(IPC|BNS|Cr\.?P\.?C\.?|BNSS|IEA|BSA|Indian Penal Code|Bharatiya Nyaya Sanhita|Bhartiya Nyaya Sanhita|Code of Criminal Procedure|Bharatiya Nagarik Suraksha Sanhita|Indian Evidence Act|Bharatiya Sakshya Adhiniyam)\b",
        )
        .expect("valid sec_before_code regex")
    })
}

fn strip_trailing_punct(s: &str) -> &str {
    s.trim_end_matches(|c: char| ",.;:".contains(c))
}

/// Extract statute citations from free text and resolve their cross-era equivalents.
pub fn parse_and_lookup(free_text: &str) -> Vec<MatchedStatute> {
    let mut results = Vec::new();
    let mut seen = HashSet::new();

    for caps in sec_before_code_re().captures_iter(free_text) {
        let sec = strip_trailing_punct(caps.get(1).expect("g1").as_str());
        let code_raw = caps.get(2).expect("g2").as_str();
        if let Some(code) = StatuteCode::parse_alias(code_raw) {
            for m in lookup(code, sec) {
                let matched = to_matched(code, m);
                if seen.insert(matched.canonical_id.clone()) {
                    results.push(matched);
                }
            }
        }
    }

    for caps in sec_after_code_re().captures_iter(free_text) {
        let code_raw = caps.get(1).expect("g1").as_str();
        let sec = strip_trailing_punct(caps.get(2).expect("g2").as_str());
        if let Some(code) = StatuteCode::parse_alias(code_raw) {
            for m in lookup(code, sec) {
                let matched = to_matched(code, m);
                if seen.insert(matched.canonical_id.clone()) {
                    results.push(matched);
                }
            }
        }
    }

    results
}

/// Return canonical pair IDs for any statutes mentioned in `text`, suitable for RAG embeddings.
pub fn canonical_statute_tokens(text: &str) -> Vec<String> {
    parse_and_lookup(text)
        .into_iter()
        .map(|m| m.canonical_id)
        .collect()
}

/// Expand a local FTS5 search query so IPC/CrPC/IEA terms automatically match BNS/BNSS/BSA equivalents
/// (and vice versa), while preserving non-statute keywords.
pub fn expand_search_query(query: &str) -> ExpandedSearchQuery {
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return ExpandedSearchQuery {
            original_query: query.to_string(),
            fts_query: String::new(),
            applied_mappings: Vec::new(),
        };
    }

    let mappings = parse_and_lookup(trimmed);
    if mappings.is_empty() {
        return ExpandedSearchQuery {
            original_query: query.to_string(),
            fts_query: trimmed.to_string(),
            applied_mappings: Vec::new(),
        };
    }

    // Collect residual keywords outside matched statute expressions
    let mut residual = sec_before_code_re().replace_all(trimmed, " ").to_string();
    residual = sec_after_code_re().replace_all(&residual, " ").to_string();
    let residual_words: Vec<&str> = residual
        .split_whitespace()
        .filter(|w| {
            let l = w.to_lowercase();
            l.len() >= 2 && !["and", "or", "of", "the", "section", "sec", "u/s"].contains(&l.as_str())
        })
        .collect();

    let mut statute_clauses = Vec::new();
    let mut seen_terms = HashSet::new();
    for m in &mappings {
        for (code, sec) in [
            (m.query_code, m.query_section.as_str()),
            (m.equivalent_code, m.equivalent_section.as_str()),
        ] {
            let base = base_section(sec);
            let c = code.short_name();
            for expr in [
                format!("\"{} {}\"", c, sec),
                format!("\"{} {}\"", c, base),
                format!("\"{} {}\"", base, c),
                format!("\"section {} {}\"", base, c),
            ] {
                if seen_terms.insert(expr.clone()) {
                    statute_clauses.push(expr);
                }
            }
        }
    }

    let statute_group = format!("({})", statute_clauses.join(" OR "));
    let fts_query = if residual_words.is_empty() {
        statute_group
    } else {
        format!("{} AND {}", statute_group, residual_words.join(" "))
    };

    ExpandedSearchQuery {
        original_query: query.to_string(),
        fts_query,
        applied_mappings: mappings,
    }
}

/// Produce human-readable statutory cross-references for a parsed judgment document.
pub fn map_document_provisions(acts: &[String], sections: &[String], text: &str) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();

    for m in parse_and_lookup(text) {
        if seen.insert(m.canonical_id.clone()) {
            out.push(format!(
                "{} Section {} <-> {} Section {} ({})",
                m.query_code.short_name(),
                m.query_section,
                m.equivalent_code.short_name(),
                m.equivalent_section,
                m.title
            ));
        }
    }

    // Fallback: if document lists a single known criminal code in `acts`, try mapping standalone `sections`
    let detected_codes: Vec<StatuteCode> = acts
        .iter()
        .filter_map(|a| {
            let l = a.to_lowercase();
            if l.contains("indian penal code") || l == "ipc" {
                Some(StatuteCode::Ipc)
            } else if l.contains("bharatiya nyaya sanhita") || l.contains("bhartiya nyaya sanhita") {
                Some(StatuteCode::Bns)
            } else if l.contains("code of criminal procedure") || l.contains("crpc") {
                Some(StatuteCode::Crpc)
            } else if l.contains("bharatiya nagarik suraksha") {
                Some(StatuteCode::Bnss)
            } else if l.contains("indian evidence act") {
                Some(StatuteCode::Iea)
            } else if l.contains("bharatiya sakshya") {
                Some(StatuteCode::Bsa)
            } else {
                None
            }
        })
        .collect();

    if detected_codes.len() == 1 {
        let code = detected_codes[0];
        for sec in sections {
            for m in lookup(code, sec) {
                if seen.insert(m.canonical_id()) {
                    out.push(m.display_pair());
                }
            }
        }
    }

    out
}
