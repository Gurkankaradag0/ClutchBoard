//! Whose profile a link or a typed Riot ID means, across renames.

use crate::api::Api;
use crate::archive::Archive;
use crate::henrik::ApiError;
use crate::models::Account;
use crate::stores::{Stores, same_riot_id};
use std::future::Future;
use std::sync::Arc;

/// What [`open`] found.
#[derive(Debug, Clone)]
pub struct Profile {
    /// Under the name the player has now.
    pub account: Account,
    /// The Riot ID that was asked for, when the player has another one now.
    pub renamed_from: Option<(String, String)>,
}

/// Where accounts come from (Henrik; faked in tests).
pub trait Accounts: Send + Sync {
    fn by_name(&self, name: &str, tag: &str, fresh: bool) -> impl Future<Output = Result<Account, ApiError>> + Send;
    fn by_puuid(&self, puuid: &str, fresh: bool) -> impl Future<Output = Result<Account, ApiError>> + Send;
}

impl Accounts for Api {
    fn by_name(&self, name: &str, tag: &str, fresh: bool) -> impl Future<Output = Result<Account, ApiError>> + Send {
        self.account(name, tag, fresh)
    }

    fn by_puuid(&self, puuid: &str, fresh: bool) -> impl Future<Output = Result<Account, ApiError>> + Send {
        self.profile_by_puuid(puuid, fresh)
    }
}

/// A link knows the puuid: the name it carries may be an old one, or someone else's by now. A
/// typed Riot ID is looked up by name, so whoever owns it wins; only when nobody does, by the
/// names players here used to have (the index, then the archived matches).
pub async fn open(source: &impl Accounts, stores: &Stores, archive: &Arc<Archive>, name: &str, tag: &str, puuid: Option<&str>, fresh: bool) -> Result<Profile, ApiError> {
    let account = match puuid {
        Some(puuid) => match source.by_puuid(puuid, fresh).await {
            Ok(a) if !a.name.is_empty() => a,
            Err(e @ ApiError::NotFound { .. }) => return Err(e),
            // Anything else: the name will do, if it still is the same player's.
            other => match source.by_name(name, tag, fresh).await {
                Ok(a) if a.puuid == puuid => a,
                _ => other?,
            },
        },
        None => match source.by_name(name, tag, fresh).await {
            Err(e @ ApiError::NotFound { .. }) => {
                let mut owners = stores.owners_of(name, tag);
                if owners.is_empty() {
                    let (archive, name, tag) = (archive.clone(), name.to_owned(), tag.to_owned());
                    owners = tokio::task::spawn_blocking(move || archive.players_named(&name, &tag)).await.unwrap_or_default();
                }
                match owners.as_slice() {
                    [owner] => source.by_puuid(owner, fresh).await?,
                    _ => return Err(e),
                }
            }
            found => found?,
        },
    };
    let (current_name, current_tag) = stores.current_name(&account.puuid).unwrap_or_else(|| (account.name.clone(), account.tag.clone()));
    let renamed_from = (!same_riot_id((name, tag), (&current_name, &current_tag))).then(|| (name.to_owned(), tag.to_owned()));
    Ok(Profile { account: Account { name: current_name, tag: current_tag, ..account }, renamed_from })
}
