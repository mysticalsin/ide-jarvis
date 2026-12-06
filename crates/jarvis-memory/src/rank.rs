//! Lesson retrieval. Scope match comes first, then measured effect.
//!
//! A lesson about the file being edited outranks a general project lesson,
//! even when the general lesson has a higher effect. Confidence, then id,
//! breaks the remaining ties. A score of zero is not a match: an empty query
//! returns nothing, and a conflicting scope field drops the lesson.

use crate::model::{Lesson, LessonQuery, LessonScope, DEFAULT_LESSON_LIMIT};

/// Points for an exact path, a lesson path that contains the query, a query
/// path that contains the lesson, then language, repo, and project.
const PATH_EXACT: u32 = 8;
const PATH_LESSON_PREFIX: u32 = 5;
const PATH_QUERY_PREFIX: u32 = 3;
const LANGUAGE_POINTS: u32 = 4;
const REPO_POINTS: u32 = 2;
const PROJECT_POINTS: u32 = 1;

pub(crate) fn retrieve<'a>(
    lessons: &'a [Lesson],
    query: &LessonQuery,
    limit: Option<usize>,
) -> Vec<&'a Lesson> {
    let limit = limit.unwrap_or(DEFAULT_LESSON_LIMIT);
    let mut ranked: Vec<(u32, &Lesson)> = lessons
        .iter()
        .filter(|lesson| lesson.status.retrievable())
        .filter_map(|lesson| scope_score(&lesson.scope, query).map(|score| (score, lesson)))
        .collect();
    ranked.sort_by(|left, right| {
        right
            .0
            .cmp(&left.0)
            .then_with(|| {
                right
                    .1
                    .effect_millis()
                    .unwrap_or(0)
                    .cmp(&left.1.effect_millis().unwrap_or(0))
            })
            .then_with(|| right.1.confidence_millis.cmp(&left.1.confidence_millis))
            .then_with(|| left.1.id.cmp(&right.1.id))
    });
    ranked
        .into_iter()
        .take(limit)
        .map(|(_, lesson)| lesson)
        .collect()
}

fn scope_score(scope: &LessonScope, query: &LessonQuery) -> Option<u32> {
    let mut score = 0;
    score += field_points(
        scope.project.as_deref(),
        query.project.as_deref(),
        PROJECT_POINTS,
    )?;
    score += field_points(scope.repo.as_deref(), query.repo.as_deref(), REPO_POINTS)?;
    score += field_points(
        scope.language.as_deref(),
        query.language.as_deref(),
        LANGUAGE_POINTS,
    )?;
    score += path_points(scope.path.as_deref(), query.path.as_deref())?;
    if score == 0 {
        None
    } else {
        Some(score)
    }
}

fn field_points(lesson: Option<&str>, query: Option<&str>, points: u32) -> Option<u32> {
    match (lesson, query) {
        (Some(left), Some(right)) if left == right => Some(points),
        (Some(_), Some(_)) => None,
        _ => Some(0),
    }
}

fn path_points(lesson: Option<&str>, query: Option<&str>) -> Option<u32> {
    match (lesson, query) {
        (Some(lesson), Some(query)) => path_relation(lesson, query),
        _ => Some(0),
    }
}

fn path_relation(lesson: &str, query: &str) -> Option<u32> {
    let lesson = lesson.trim_matches('/');
    let query = query.trim_matches('/');
    if lesson == query {
        return Some(PATH_EXACT);
    }
    if path_is_prefix(lesson, query) {
        return Some(PATH_LESSON_PREFIX);
    }
    if path_is_prefix(query, lesson) {
        return Some(PATH_QUERY_PREFIX);
    }
    None
}

fn path_is_prefix(prefix: &str, full: &str) -> bool {
    full.starts_with(prefix) && full.as_bytes().get(prefix.len()) == Some(&b'/')
}

pub(crate) fn tokens(text: &str) -> std::collections::BTreeSet<String> {
    text.split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|word| word.len() >= 2)
        .map(|word| word.to_ascii_lowercase())
        .collect()
}

pub(crate) fn overlap(query: &str, content: &str, context: &str) -> u32 {
    let needles = tokens(query);
    if needles.is_empty() {
        return 0;
    }
    let mut haystack = tokens(content);
    haystack.extend(tokens(context));
    u32::try_from(needles.intersection(&haystack).count()).unwrap_or(0)
}
