//! `target=level,...` filtering with the same parse and match rules `tracing_subscriber::filter::Targets` had: a
//! directive is `level`, `target`, `target=level` or `target[{field,...}]=level`; the most specific directive whose
//! target prefixes the event's target decides, and an event no directive covers is off.

use std::cmp::Ordering;

use fileid_log::Level;
use fileid_log::level_filters::LevelFilter;

#[derive(Clone, Debug)]
struct Directive {
    target: Option<String>,
    fields: Vec<String>,
    level: LevelFilter,
}

impl Directive {
    fn parse(text: &str) -> Option<Self> {
        let mut parts = text.split('=');
        let head = parts.next()?;
        let Some(level) = parts.next() else {
            return Some(match head.parse::<LevelFilter>() {
                Ok(level) => Self { target: None, fields: Vec::new(), level },
                Err(_) => Self { target: Some(head.to_owned()), fields: Vec::new(), level: LevelFilter::TRACE },
            });
        };
        if parts.next().is_some() {
            return None;
        }
        let mut pieces = head.split("[{");
        let target = pieces.next().map(str::to_owned);
        let mut fields = Vec::new();
        if let Some(list) = pieces.next() {
            if pieces.next().is_some() || !list.ends_with("}]") {
                return None;
            }
            fields.extend(list.trim_end_matches("}]").split(',').filter(|name| !name.is_empty()).map(str::to_owned));
        }
        Some(Self { target, fields, level: level.parse().ok()? })
    }

    /// Most specific first: a longer target, then more fields; ties fall back to the text so the order is total.
    fn specificity(&self, other: &Self) -> Ordering {
        self.target
            .as_ref()
            .map(String::len)
            .cmp(&other.target.as_ref().map(String::len))
            .then_with(|| self.fields.len().cmp(&other.fields.len()))
            .then_with(|| self.target.cmp(&other.target).then_with(|| self.fields.cmp(&other.fields)))
            .reverse()
    }

    fn covers(&self, target: &str, fields: Option<&dyn Fn(&str) -> bool>) -> bool {
        if self.target.as_ref().is_some_and(|prefix| !target.starts_with(prefix.as_str())) {
            return false;
        }
        match fields {
            Some(has) => self.fields.iter().all(|name| has(name)),
            None => self.fields.is_empty(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct Filter {
    directives: Vec<Directive>,
    max: LevelFilter,
}

impl Filter {
    pub fn with_default(level: LevelFilter) -> Self {
        let mut filter = Self { directives: Vec::new(), max: LevelFilter::OFF };
        filter.add(Directive { target: None, fields: Vec::new(), level });
        filter
    }

    /// `None` when any directive in the comma-separated list does not parse.
    pub fn parse(spec: &str) -> Option<Self> {
        let mut filter = Self { directives: Vec::new(), max: LevelFilter::OFF };
        for directive in spec.split(',') {
            filter.add(Directive::parse(directive)?);
        }
        Some(filter)
    }

    /// A later directive for the same target and fields replaces the earlier one; the maximum level keeps both.
    fn add(&mut self, directive: Directive) {
        self.max = self.max.max(directive.level);
        match self.directives.binary_search_by(|probe| probe.specificity(&directive)) {
            Ok(at) => self.directives[at] = directive,
            Err(at) => self.directives.insert(at, directive),
        }
    }

    pub fn max_level(&self) -> LevelFilter {
        self.max
    }

    /// Ignores directives that name fields, since there is no event to read them from.
    pub fn would_enable(&self, target: &str, level: &Level) -> bool {
        self.decide(target, *level, None)
    }

    /// `has_field` answers for the event's own field names; directives that name fields only match events that have
    /// them all.
    pub(crate) fn enabled(&self, target: &str, level: Level, has_field: &dyn Fn(&str) -> bool) -> bool {
        self.decide(target, level, Some(has_field))
    }

    fn decide(&self, target: &str, level: Level, fields: Option<&dyn Fn(&str) -> bool>) -> bool {
        self.directives.iter().find(|directive| directive.covers(target, fields)).is_some_and(|directive| directive.level >= level)
    }
}
