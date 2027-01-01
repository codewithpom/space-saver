//! The AI's view. A hidden path gets exactly the answer a missing one would.

use crate::*;
use std::thread;
use std::time::Duration;

const QUIET: Duration = Duration::from_secs(3);

fn short_name(path: &str) -> String {
    let trimmed = path.trim_end_matches(['\\', '/']);
    trimmed.rsplit(['\\', '/']).next().unwrap_or(trimmed).to_string()
}

impl AppCore {
    fn hidden_from_ai(&self) -> AppResult<Vec<Vec<String>>> {
        let folders: Vec<String> = self.deps.store.setting(HIDDEN_KEY)?.unwrap_or_default();
        Ok(folders.iter().map(|f| key(f)).filter(|k| !k.is_empty()).collect())
    }

    /// Shows what the AI is doing, until it has been quiet for a few seconds.
    fn looking_at(&self, what: String) {
        let first = lock(&self.ai_seen).replace(Instant::now()).is_none();
        self.emit(AppEvent::ClaudeActive { what: Some(what) });
        if !first {
            return;
        }
        let me = self.me.clone();
        let timer = thread::Builder::new().name("ai-quiet".into()).spawn(move || {
            let mut wait = QUIET;
            loop {
                thread::sleep(wait);
                let Some(core) = me.upgrade() else { return };
                let mut seen = lock(&core.ai_seen);
                let idle = seen.map_or(QUIET, |at| at.elapsed());
                if idle >= QUIET {
                    *seen = None;
                    drop(seen);
                    core.emit(AppEvent::ClaudeActive { what: None });
                    return;
                }
                wait = QUIET - idle;
            }
        });
        if timer.is_err() {
            *lock(&self.ai_seen) = None;
            self.emit(AppEvent::ClaudeActive { what: None });
        }
    }

    fn ai_query(&self, q: &ItemQuery) -> AppResult<Page> {
        self.looking_at(q.under.as_deref().map_or_else(|| "your disk".into(), short_name));
        let unseen = self.hidden_from_ai()?;
        self.with_disk(|d| hidden::query(&d.index, &d.root, &unseen, q, now()))
    }

    fn ai_findings(&self) -> AppResult<Vec<Finding>> {
        let unseen = self.hidden_from_ai()?;
        let mut found = self.findings()?;
        for finding in &mut found {
            finding.items.retain(|i| {
                let path = key(&i.path);
                !unseen.iter().any(|h| path.starts_with(h))
            });
            finding.allocated = finding.items.iter().fold(0u64, |sum, i| sum.saturating_add(i.allocated));
        }
        found.retain(|f| !f.items.is_empty());
        found.sort_by(|a, b| b.allocated.cmp(&a.allocated).then_with(|| a.recipe_id.cmp(&b.recipe_id)));
        Ok(found)
    }

    fn explain(&self, path: &str) -> AppResult<Explanation> {
        let unseen = self.hidden_from_ai()?;
        let asked = key(path);
        let recipes = self.enabled_recipes()?;
        let (item, recipe) = self.with_disk(|d| {
            if unseen.iter().any(|h| asked.starts_with(h)) {
                return Err(AppError::NotFound(path.to_string()));
            }
            let item = d.index.item(path)?;
            let env = scan_env(&d.root, &*self.deps.env);
            let recipe = recipes::recipe_for(&item.path, &recipes, &d.index, &env).cloned();
            Ok((item, recipe))
        })?;
        if let Err(refusal) = self.deps.cleaner.check(Path::new(&item.path)) {
            let mut reason = refusal.reason;
            // The guard may name something found inside a hidden folder.
            if unseen.iter().any(|h| h.starts_with(&asked)) {
                reason = "It cannot be removed.".into();
            }
            return Ok(Explanation { item, tier: Tier::Protected, reason, recipe_id: None });
        }
        let (tier, reason) = match &recipe {
            Some(r) => {
                let tier = r.effective_tier();
                let who = match tier {
                    Tier::Safe => "It rebuilds itself, so it can be cleaned without approval.",
                    _ => "Only the person can approve removing it, in the app.",
                };
                (tier, format!("{} {who} Restore: {}", r.summary, r.restore))
            }
            None => (
                Tier::Review,
                "No cleanup rule covers it. Only the person can approve removing it, in the app.".into(),
            ),
        };
        Ok(Explanation { item, tier, reason, recipe_id: recipe.map(|r| r.id) })
    }
}

impl AppBackend for AppCore {
    fn disk_overview(&self) -> AppResult<Overview> {
        self.looking_at("your disk".into());
        match self.ai_findings() {
            Ok(found) => Ok(self.overview_of(&found)),
            Err(AppError::NotScanned) => Ok(self.overview_of(&[])),
            Err(e) => Err(e),
        }
    }

    fn top_items(&self, query: ItemQuery) -> AppResult<Page> {
        self.ai_query(&query)
    }

    fn search(&self, query: ItemQuery) -> AppResult<Page> {
        self.ai_query(&query)
    }

    fn explain_path(&self, path: &str) -> AppResult<Explanation> {
        self.looking_at(short_name(path));
        self.explain(path)
    }

    fn find_junk(&self) -> AppResult<Vec<Finding>> {
        self.looking_at("what can be cleaned".into());
        self.ai_findings()
    }

    fn what_grew(&self, drive: &str, since_days: u32, limit: usize) -> AppResult<GrowthReport> {
        self.looking_at(short_name(drive));
        let unseen = self.hidden_from_ai()?;
        let (from, to) = self.deps.store.pick_since(&drive_of(drive), since_days, now())?;
        let mut report = self.deps.store.compare(from.id, to.id, usize::MAX)?;
        report.rows.retain(|r| {
            let path = key(&r.path);
            !unseen.iter().any(|h| path.starts_with(h))
        });
        report.rows.truncate(match limit {
            0 => DEFAULT_LIMIT,
            n => n.min(MAX_LIMIT),
        });
        Ok(report)
    }

    fn propose_cleanup(&self, items: Vec<ProposedItem>) -> AppResult<ProposalResult> {
        self.looking_at("the cleanup list".into());
        let unseen = self.hidden_from_ai()?;
        let mut result = self.propose(items, Actor::Claude, &unseen)?;
        let cart = self.cart();
        for refusal in &mut result.refused {
            if refusal.reason == NOT_IN_SCAN {
                continue;
            }
            let path = key(&refusal.path);
            // Reasons can name a hidden folder inside, or a hidden item already listed.
            let holds_hidden = unseen.iter().any(|h| h.starts_with(&path));
            let meets_hidden = cart.iter().any(|item| {
                let other = key(&item.path);
                overlaps(&path, &other) && unseen.iter().any(|h| other.starts_with(h))
            });
            if holds_hidden || meets_hidden {
                refusal.reason = "It cannot be added.".into();
            }
        }
        Ok(result)
    }

    fn clean_safe(&self, recipe_ids: Vec<String>) -> AppResult<CleanupReport> {
        self.looking_at("safe caches".into());
        let unseen = self.hidden_from_ai()?;
        self.run_safe(&recipe_ids, Actor::Claude, &unseen)
    }

    fn cleanup_status(&self) -> AppResult<Vec<CartItem>> {
        self.looking_at("the cleanup list".into());
        let unseen = self.hidden_from_ai()?;
        Ok(self
            .cart()
            .into_iter()
            .filter(|item| {
                let path = key(&item.path);
                !unseen.iter().any(|h| path.starts_with(h))
            })
            .collect())
    }
}
