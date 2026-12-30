//! CLI handlers for `axrel skill` governance commands (daemon-first with offline fallback).

use axrel_infra::AxrelPaths;
use axrel_infra::reconciler::user_home_dir;
use axrel_infra::skill_adopt::{adopt_skill, scan_unmanaged};
use axrel_infra::skill_check::check_skill_requirements;
use axrel_infra::skill_config::list_vault_skills;
use axrel_infra::skill_drift::{detect_drift, repair_drift};
use axrel_infra::skill_import::{ImportOptions, import_skill_source};
use axrel_ipc::{
    AdoptSkillRequest, AgentErrorEnvelope, SkillCheckResponse, SkillDriftResponse,
    SkillImportRequest, SkillUnmanagedResponse, SkillsListResponse,
};
use clap::Subcommand;

use crate::skill_cmd_common::{
    call, envelope, from_body, output_json, print_check, run_toggle_skill,
};
use crate::sync_cmd::url_escape;

#[derive(Subcommand)]
pub enum SkillCommand {
    /// List vault skills with metadata and enabled flags
    List,
    /// Import skills from a folder, archive or Git URL
    Import {
        source: String,
        #[arg(long = "ref")]
        ref_name: Option<String>,
        #[arg(long)]
        subpath: Option<String>,
        #[arg(long)]
        name: Option<String>,
        #[arg(long)]
        replace: bool,
        #[arg(long)]
        dry_run: bool,
        #[arg(long)]
        yes: bool,
    },
    /// List unmanaged hand-written skills across hosts
    Unmanaged {
        #[arg(long)]
        agent: Option<String>,
    },
    /// Adopt a host skill directory into the vault non-destructively
    Adopt {
        agent: String,
        dir_name: String,
        #[arg(long)]
        location: Option<String>,
        #[arg(long)]
        rename: Option<String>,
    },
    /// Delete a skill from the vault and remove its host links
    Rm { name: String },
    /// Enable a skill globally and sync hosts
    Enable { name: String },
    /// Disable a skill globally and sync hosts
    Disable { name: String },
    /// Check requires.commands/secrets/tools dependencies
    Check { name: Option<String> },
    /// Show vault git history for one skill
    History {
        name: String,
        #[arg(long, default_value_t = 20)]
        limit: usize,
    },
    /// Roll back one skill directory to a previous revision
    Rollback {
        name: String,
        rev: String,
        #[arg(long)]
        force: bool,
    },
    /// Detect (and optionally repair) skill delivery drift
    Drift {
        #[arg(long)]
        repair: bool,
    },
}

#[allow(clippy::cognitive_complexity, clippy::needless_return)]
pub async fn run_skill_cmd(
    action: SkillCommand,
    paths: &AxrelPaths,
    json: bool,
) -> Result<(), AgentErrorEnvelope> {
    match action {
        SkillCommand::List => match call(paths, "GET", "/v1/skills", None).await {
            Ok(Ok(body)) => {
                if json {
                    println!("{body}");
                } else if let Ok(resp) = serde_json::from_str::<SkillsListResponse>(&body) {
                    for skill in resp.skills {
                        println!(
                            "{}  enabled={}  valid={}  {}",
                            skill.name, skill.enabled, skill.valid, skill.description
                        );
                    }
                }
                return Ok(());
            }
            Ok(Err((code, body))) => return Err(from_body(code, &body)),
            Err(_) => {
                let skills = list_vault_skills(&paths.vault_dir())
                    .map_err(|e| envelope("skills_list_failed", e.to_string(), "Check vault"))?;
                if json {
                    return output_json(&SkillsListResponse { skills });
                }
                for skill in skills {
                    println!(
                        "{}  enabled={}  valid={}  {}",
                        skill.name, skill.enabled, skill.valid, skill.description
                    );
                }
                return Ok(());
            }
        },
        SkillCommand::Import {
            source,
            ref_name,
            subpath,
            name,
            replace,
            dry_run,
            yes,
        } => {
            let req = SkillImportRequest {
                source: source.clone(),
                ref_name: ref_name.clone(),
                subpath: subpath.clone(),
                name: name.clone(),
                replace,
                dry_run,
                yes,
            };
            let payload = serde_json::to_string(&req)
                .map_err(|e| envelope("encode_failed", e.to_string(), "Retry"))?;
            match call(paths, "POST", "/v1/skills/import", Some(payload)).await {
                Ok(Ok(body)) => {
                    if json {
                        println!("{body}");
                    } else if let Ok(resp) =
                        serde_json::from_str::<axrel_ipc::SkillImportResponse>(&body)
                    {
                        let had_skills = !resp.skills.is_empty();
                        for skill in &resp.skills {
                            println!("imported {} -> {}", skill.name, skill.path);
                        }
                        for candidate in &resp.candidates {
                            if !had_skills {
                                println!(
                                    "candidate {} valid={} {}",
                                    candidate.relative_path,
                                    candidate.valid,
                                    candidate.name.clone().unwrap_or_default()
                                );
                            }
                        }
                    }
                    return Ok(());
                }
                Ok(Err((code, body))) => return Err(from_body(code, &body)),
                Err(_) => {
                    let options = ImportOptions {
                        ref_name,
                        subpath,
                        name,
                        replace,
                        dry_run,
                        yes,
                    };
                    let response = import_skill_source(&paths.vault_dir(), &source, &options)
                        .map_err(|e| {
                            envelope(
                                "skill_import_failed",
                                e.to_string(),
                                "Verify the source path/URL and retry with --dry-run --json",
                            )
                        })?;
                    if json {
                        return output_json(&response);
                    }
                    println!("imported {} skill(s)", response.skills.len());
                    return Ok(());
                }
            }
        }
        SkillCommand::Unmanaged { agent } => {
            let uri = match &agent {
                Some(a) => format!("/v1/skills/unmanaged?agent={}", url_escape(a)),
                None => "/v1/skills/unmanaged".to_owned(),
            };
            match call(paths, "GET", &uri, None).await {
                Ok(Ok(body)) => {
                    if json {
                        println!("{body}");
                    } else if let Ok(resp) = serde_json::from_str::<SkillUnmanagedResponse>(&body) {
                        for item in resp.skills {
                            println!(
                                "{}  {}  kind={} foreign={} valid={} {}",
                                item.agent,
                                item.dir_name,
                                item.kind,
                                item.foreign_link,
                                item.valid,
                                item.reason.unwrap_or_default()
                            );
                        }
                    }
                    return Ok(());
                }
                Ok(Err((code, body))) => return Err(from_body(code, &body)),
                Err(_) => {
                    let skills = scan_unmanaged(paths, &user_home_dir(), agent.as_deref());
                    if json {
                        return output_json(&SkillUnmanagedResponse { skills });
                    }
                    for item in skills {
                        println!("{}  {}  valid={}", item.agent, item.dir_name, item.valid);
                    }
                    return Ok(());
                }
            }
        }
        SkillCommand::Adopt {
            agent,
            dir_name,
            location,
            rename,
        } => {
            let req = AdoptSkillRequest {
                agent,
                dir_name,
                location,
                rename,
            };
            let payload = serde_json::to_string(&req)
                .map_err(|e| envelope("encode_failed", e.to_string(), "Retry"))?;
            match call(paths, "POST", "/v1/skills/adopt", Some(payload)).await {
                Ok(Ok(body)) => {
                    if json {
                        println!("{body}");
                    } else if let Ok(resp) =
                        serde_json::from_str::<axrel_ipc::AdoptSkillResponse>(&body)
                    {
                        println!("adopted {} -> {}", resp.name, resp.vault_path);
                    } else {
                        println!("adopted skill");
                    }
                    return Ok(());
                }
                Ok(Err((code, body))) => return Err(from_body(code, &body)),
                Err(_) => {
                    let response = adopt_skill(paths, &user_home_dir(), &req).map_err(|e| {
                        envelope("skill_adopt_failed", e.to_string(), "Fix and retry")
                    })?;
                    if json {
                        return output_json(&response);
                    }
                    println!("adopted {} -> {}", response.name, response.vault_path);
                    return Ok(());
                }
            }
        }
        SkillCommand::Rm { name } => {
            match call(
                paths,
                "DELETE",
                &format!("/v1/skills/{}", url_escape(&name)),
                None,
            )
            .await
            {
                Ok(Ok(body)) => {
                    if json {
                        println!("{body}");
                    } else {
                        println!("removed skill {name}");
                    }
                    let sync_payload =
                        serde_json::to_string(&axrel_ipc::AgentsSyncRequest::default())
                            .unwrap_or_else(|_| "{}".to_owned());
                    let _ = call(paths, "POST", "/v1/agents/sync", Some(sync_payload)).await;
                    Ok(())
                }
                Ok(Err((code, body))) => Err(from_body(code, &body)),
                Err(err) => Err(err),
            }
        }
        SkillCommand::Enable { name } => run_toggle_skill(paths, json, &name, true).await,
        SkillCommand::Disable { name } => run_toggle_skill(paths, json, &name, false).await,
        SkillCommand::Check { name } => {
            let uri = match &name {
                Some(n) => format!("/v1/skills/{}/check", url_escape(n)),
                None => "/v1/skills/check".to_owned(),
            };
            match call(paths, "GET", &uri, None).await {
                Ok(Ok(body)) => {
                    if json {
                        println!("{body}");
                    } else if let Ok(resp) = serde_json::from_str::<SkillCheckResponse>(&body) {
                        print_check(&resp);
                    }
                    return Ok(());
                }
                Ok(Err((code, body))) => return Err(from_body(code, &body)),
                Err(_) => {
                    let resp = check_skill_requirements(paths, name.as_deref());
                    if json {
                        return output_json(&resp);
                    }
                    print_check(&resp);
                    return Ok(());
                }
            }
        }
        SkillCommand::History { name, limit } => {
            crate::skill_cmd_common::run_history(paths, json, &name, limit).await
        }
        SkillCommand::Rollback { name, rev, force } => {
            crate::skill_cmd_common::run_rollback(paths, json, &name, &rev, force).await
        }
        SkillCommand::Drift { repair } => {
            match call(
                paths,
                if repair { "POST" } else { "GET" },
                if repair {
                    "/v1/skills/drift/repair"
                } else {
                    "/v1/skills/drift"
                },
                if repair { Some("{}".to_owned()) } else { None },
            )
            .await
            {
                Ok(Ok(body)) => {
                    if json {
                        println!("{body}");
                    } else if let Ok(resp) = serde_json::from_str::<SkillDriftResponse>(&body) {
                        for item in resp.items {
                            println!(
                                "{} {} {} {}",
                                item.kind,
                                item.agent,
                                item.path,
                                item.repair.unwrap_or_default()
                            );
                        }
                        println!("repaired={}", resp.repaired);
                    }
                    return Ok(());
                }
                Ok(Err((code, body))) => return Err(from_body(code, &body)),
                Err(_) => {
                    let (items, repaired) = if repair {
                        repair_drift(paths, &user_home_dir())
                    } else {
                        (detect_drift(paths, &user_home_dir()), 0)
                    };
                    if json {
                        return output_json(&SkillDriftResponse { items, repaired });
                    }
                    for item in items {
                        println!("{} {} {}", item.kind, item.agent, item.path);
                    }
                    println!("repaired={repaired}");
                    return Ok(());
                }
            }
        }
    }
}
