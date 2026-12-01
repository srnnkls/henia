# Go test disposition

Every Go test of henia-go v0.1.0-alpha.37 (114a348), as `go test -list '.*' ./...` reports it: 463 `Test` functions in 22 packages. The scope's 465 also counts the two `TestMain` harnesses in `internal/cli` and `internal/preload`, which are not tests.

A row is `ported` to a named Rust test in the module of the crate layout (design.md) that ports its package, or `retired` with the decision that removes the behaviour it checks. A ported row's reason names the decision that changes its expectation. Status is `open` until the port task owning the module writes the Rust test or confirms the retirement, then `done`; HRS-023 checks that no row is `open` (TR-1).

| Package | Tests | Ported | Retired |
|---|---|---|---|
| internal/artifact | 16 | 16 | 0 |
| internal/build | 22 | 22 | 0 |
| internal/caller | 1 | 1 | 0 |
| internal/canonical | 2 | 2 | 0 |
| internal/cli | 50 | 50 | 0 |
| internal/components | 23 | 22 | 1 |
| internal/config | 30 | 30 | 0 |
| internal/deps | 14 | 14 | 0 |
| internal/library | 28 | 28 | 0 |
| internal/lint | 58 | 54 | 4 |
| internal/markup | 40 | 0 | 40 |
| internal/pattern | 39 | 0 | 39 |
| internal/pipeline | 1 | 1 | 0 |
| internal/preload | 16 | 16 | 0 |
| internal/profile | 23 | 23 | 0 |
| internal/reference | 26 | 25 | 1 |
| internal/similarity | 4 | 4 | 0 |
| internal/slots | 17 | 17 | 0 |
| internal/target | 10 | 10 | 0 |
| internal/templating | 1 | 1 | 0 |
| internal/transform | 28 | 25 | 3 |
| internal/units | 14 | 14 | 0 |
| total | 463 | 375 | 88 |

## internal/artifact

| Package | Go test | Disposition | Rust module | Rust test | Reason | Status |
|---|---|---|---|---|---|---|
| internal/artifact | TestArtifactFullName | ported | `artifact` | `artifact::tests::artifact_full_name` |  | done |
| internal/artifact | TestArtifactNamespaceField | ported | `artifact` | `artifact::tests::artifact_namespace_field` |  | done |
| internal/artifact | TestArtifactRender | ported | `build` | `build::tests::artifact_render` | render belongs to profile compile and build (domain.md) | done |
| internal/artifact | TestArtifactRenderEmptyFrontmatter | ported | `build` | `build::tests::artifact_render_empty_frontmatter` | render belongs to profile compile and build (domain.md) | done |
| internal/artifact | TestDiscoverArtifacts | ported | `artifact` | `artifact::tests::discover_artifacts` | AD-14: discovery is pure over `Host::tree`'s listing for builds (domain.md) | done |
| internal/artifact | TestDiscoverLinkedArtifactDirectory | ported | `artifact` | `artifact::tests::discover_linked_artifact_directory` | AD-14: discovery is pure over `Host::tree`'s listing for builds (domain.md) | done |
| internal/artifact | TestFilesAppliesFiltersToRoot | ported | `host` | `host::tests::files_applies_filters_to_root` | AD-14: the walk is `host::System::walk`; dir and file filters run in pure discovery over its listing (domain.md) | done |
| internal/artifact | TestFilesSkipsDotAndToolingDirsBelowRoot | ported | `host` | `host::tests::files_skips_dot_and_tooling_dirs_below_root` | AD-14: the walk is `host::System::walk`; dir and file filters run in pure discovery over its listing (domain.md) | done |
| internal/artifact | TestFilesSkipsGitIgnoredBelowRoot | ported | `host` | `host::tests::files_skips_git_ignored_below_root` | AD-14: the walk is `host::System::walk`; dir and file filters run in pure discovery over its listing (domain.md) | done |
| internal/artifact | TestFrontmatterBoundaries | ported | `artifact` | `artifact::tests::frontmatter_boundaries` |  | done |
| internal/artifact | TestMainFileName | ported | `artifact` | `artifact::tests::main_file_name` |  | done |
| internal/artifact | TestPackageResources | ported | `artifact` | `artifact::tests::package_resources` |  | done |
| internal/artifact | TestParseFrontmatter | ported | `artifact` | `artifact::tests::parse_frontmatter` |  | done |
| internal/artifact | TestParseNoFrontmatter | ported | `artifact` | `artifact::tests::parse_no_frontmatter` |  | done |
| internal/artifact | TestTypeFromPath | ported | `artifact` | `artifact::tests::type_from_path` |  | done |
| internal/artifact | TestWalkRejectsSymlinkCycle | ported | `host` | `host::tests::walk_rejects_symlink_cycle` | AD-14: the walk is `host::System::walk`; dir and file filters run in pure discovery over its listing (domain.md) | done |

## internal/build

| Package | Go test | Disposition | Rust module | Rust test | Reason | Status |
|---|---|---|---|---|---|---|
| internal/build | TestBuildConfigArtifact | ported | `build` | `build::tests::build_config_artifact` | the `[statusline] file` half belongs to henia-cli (HRS-022), which reads the file through `Host` into the script before build | done |
| internal/build | TestBuildFiltersByHarnessArtifacts | ported | `build` | `build::tests::build_filters_by_harness_artifacts` |  | done |
| internal/build | TestBuildLocalSource | ported | `build` | `build::tests::build_local_source` |  | done |
| internal/build | TestBuildMultipleLocalSourcesAndHarnesses | ported | `build` | `build::tests::build_multiple_local_sources_and_harnesses` |  | done |
| internal/build | TestBuildRejectsInvalidHarnessAndCancellation | ported | `build` | `build::tests::build_rejects_invalid_harness_and_cancellation` | the cancellation half retires: a pure build has no cancellation | done |
| internal/build | TestBuildTransformApplied | ported | `build` | `build::tests::build_transform_applied` |  | done |
| internal/build | TestCatalog | ported | `build` | `build::tests::catalog` |  | done |
| internal/build | TestCleanBuildCannotReplaceCanonicalSource | ported | `build` | `build::tests::clean_build_cannot_replace_canonical_source` |  | done |
| internal/build | TestCleanBuildPrunesAndKeepsPreviousOutputOnFailure | ported | `build` | `build::tests::clean_build_prunes_and_keeps_previous_output_on_failure` |  | done |
| internal/build | TestDependencyComponents | ported | `build` | `build::tests::dependency_components` | the removed-composition half is `component::tests::load_reports_removed_templates` | done |
| internal/build | TestDependencyHarnessDefaults | ported | `build` | `build::tests::dependency_harness_defaults` | the Rust port tests through the CLI-level first-owner rule (`tables()`); the own-skill expectation is henia-go's CLI output, while Go's own test calls `build.Run` below that rule | done |
| internal/build | TestLinkedSourceTreeBuildsLikeRealTree | ported | `build` | `build::tests::linked_source_tree_builds_like_real_tree` |  | done |
| internal/build | TestNativeAgentsAndSupportingDocuments | ported | `build` | `build::tests::native_agents_and_supporting_documents` |  | done |
| internal/build | TestOutputAliasCannotOverwriteSource | ported | `build` | `build::tests::output_alias_cannot_overwrite_source` |  | done |
| internal/build | TestOutputCollision | ported | `build` | `build::tests::output_collision` |  | done |
| internal/build | TestOutputInsideSource | ported | `build` | `build::tests::output_inside_source` |  | done |
| internal/build | TestSupportFileLinkedOutsideSourceBuilds | ported | `build` | `build::tests::support_file_linked_outside_source_builds` |  | done |
| internal/build | TestSupportFileReadsFromItsRoot | ported | `build` | `build::tests::support_file_reads_from_its_root` |  | done |
| internal/build | TestSupportFileSourceCannotLeaveSource | ported | `build` | `build::tests::support_file_source_cannot_leave_source` |  | done |
| internal/build | TestSupportingDocumentsRenderReferences | ported | `build` | `build::tests::supporting_documents_render_references` |  | done |
| internal/build | TestSupportingDocumentsResolveDirectives | ported | `build` | `build::tests::supporting_documents_resolve_directives` | the preload resolver belongs to henia-cli (HRS-022); `build::expand_support` leaves the preloads | done |
| internal/build | TestSupportingFilesParticipateInPreflight | ported | `build` | `build::tests::supporting_files_participate_in_preflight` |  | done |

## internal/caller

| Package | Go test | Disposition | Rust module | Rust test | Reason | Status |
|---|---|---|---|---|---|---|
| internal/caller | TestHarness | ported | `host` | `host::tests::harness` |  | done |

## internal/canonical

| Package | Go test | Disposition | Rust module | Rust test | Reason | Status |
|---|---|---|---|---|---|---|
| internal/canonical | TestCanonicalRejectsIncorrectTypes | ported | `artifact` | `artifact::tests::canonical_rejects_incorrect_types` |  | done |
| internal/canonical | TestRoundTripKeepsFalseEmptyAndExtra | ported | `artifact` | `artifact::tests::round_trip_keeps_false_empty_and_extra` |  | done |

## internal/cli

| Package | Go test | Disposition | Rust module | Rust test | Reason | Status |
|---|---|---|---|---|---|---|
| internal/cli | TestApplyOwnsOnlyWhatItInstalled | ported | `install` | `install::tests::cli::apply_owns_only_what_it_installed` |  | done |
| internal/cli | TestApplyRefusesSymlinkedDirectories | ported | `install` | `install::tests::cli::apply_refuses_symlinked_directories` |  | done |
| internal/cli | TestBuildAddsProjectHarnessesToDependencyHarnesses | ported | `henia-cli` | `tests/write.rs::build_adds_project_harnesses_to_dependency_harnesses` |  | done |
| internal/cli | TestBuildAppliesProjectModesUnderDependencyHarness | ported | `henia-cli` | `tests/write.rs::build_applies_project_modes_under_dependency_harness` |  | done |
| internal/cli | TestBuildAppliesProjectStrictnessToDependencies | ported | `henia-cli` | `tests/write.rs::build_applies_project_strictness_to_dependencies` |  | done |
| internal/cli | TestBuildExplicitConfigOverridesSourceConfig | ported | `henia-cli` | `tests/write.rs::build_explicit_config_overrides_source_config` |  | done |
| internal/cli | TestBuildKeepsDependencyHarnessStrictnessToItsOwner | ported | `henia-cli` | `tests/write.rs::build_keeps_dependency_harness_strictness_to_its_owner` |  | done |
| internal/cli | TestBuildLayersUserAndProjectConfigOverADependencyHarness | ported | `henia-cli` | `tests/write.rs::build_layers_user_and_project_config_over_a_dependency_harness` |  | done |
| internal/cli | TestBuildMultipleHarnesses | ported | `henia-cli` | `tests/write.rs::build_multiple_harnesses` |  | done |
| internal/cli | TestBuildOutputSettingAndCLIOverride | ported | `henia-cli` | `tests/write.rs::build_output_setting_and_cli_override` |  | done |
| internal/cli | TestBuildPreflightAndSelection | ported | `henia-cli` | `tests/write.rs::build_preflight_and_selection` | input migration: Go's flat `skills/a.md` and `skills/z.md` become named `skills/<name>/SKILL.md` documents; its no-output oracle held only because both failed the canonical-name check, and henia-go alpha.37 on the migrated fixture writes `skills/a` and exits 1 | done |
| internal/cli | TestBuildProfilesWithTemplatesAndSidecars | ported | `henia-cli` | `tests/write.rs::build_profiles_with_templates_and_sidecars` |  | done |
| internal/cli | TestBuildReadsSourceConfig | ported | `henia-cli` | `tests/write.rs::build_reads_source_config` |  | done |
| internal/cli | TestBuildReusesDependencyHarnesses | ported | `henia-cli` | `tests/write.rs::build_reuses_dependency_harnesses` |  | done |
| internal/cli | TestBuildWithoutSourceConfigReadsWorkingDirectoryConfig | ported | `henia-cli` | `tests/write.rs::build_without_source_config_reads_working_directory_config` |  | done |
| internal/cli | TestCheckoutsSwitchToALockThatDropsADeployedFile | ported | `henia-cli` | `tests/write.rs::checkouts_switch_to_a_lock_that_drops_a_deployed_file` |  | done |
| internal/cli | TestDefaultConfigNeedsMergedFile | ported | `install` | `install::tests::cli::default_config_needs_merged_file` |  | done |
| internal/cli | TestFmtCheckListsChangedFilesWithoutWriting | ported | `henia-cli` | `tests/fmt.rs::fmt_check_lists_changed_files_without_writing` |  | done |
| internal/cli | TestFmtLeavesCanonicalFilesUntouched | ported | `henia-cli` | `tests/fmt.rs::fmt_leaves_canonical_files_untouched` |  | done |
| internal/cli | TestFmtRewritesNestedFencesIdempotently | ported | `henia-cli` | `tests/fmt.rs::fmt_rewrites_nested_fences_idempotently` |  | done |
| internal/cli | TestGlobalInstallConfig | ported | `install` | `install::tests::cli::global_install_config` |  | done |
| internal/cli | TestGlobalInstallIntoAnotherTargetKeepsTheFirst | ported | `install` | `install::tests::cli::global_install_into_another_target_keeps_the_first` |  | done |
| internal/cli | TestGlobalInstallKeepsHarnessStrictnessToItsOwner | ported | `install` | `install::tests::cli::global_install_keeps_harness_strictness_to_its_owner` |  | done |
| internal/cli | TestGlobalInstallLayersUserConfigOverTheConfiguringPackage | ported | `install` | `install::tests::cli::global_install_layers_user_config_over_the_configuring_package` |  | done |
| internal/cli | TestHelpDescribesCompilerBoundary | ported | `henia-cli` | `tests/read.rs::help_describes_compiler_boundary` |  | done |
| internal/cli | TestInstallTargets | ported | `install` | `install::tests::cli::install_targets` |  | done |
| internal/cli | TestLintDefaultsToPackageContents | ported | `henia-cli` | `tests/read.rs::lint_defaults_to_package_contents` |  | done |
| internal/cli | TestLintJSONAndExitStatus | ported | `henia-cli` | `tests/read.rs::lint_json_and_exit_status` | AD-12: findings exit 1, errors exit 2 | done |
| internal/cli | TestLintLoadsDependencyModules | ported | `henia-cli` | `tests/read.rs::lint_loads_dependency_modules` |  | done |
| internal/cli | TestLintReportsSlotsResolutionLeavesUnprovided | ported | `henia-cli` | `tests/read.rs::lint_reports_slots_resolution_leaves_unprovided` |  | done |
| internal/cli | TestLintRulesFromConfig | ported | `henia-cli` | `tests/read.rs::lint_rules_from_config` |  | done |
| internal/cli | TestLintSemanticConfigAndJSON | ported | `henia-cli` | `tests/read.rs::lint_semantic_config_and_json` |  | done |
| internal/cli | TestLintSimilarityConfigAndJSON | ported | `henia-cli` | `tests/read.rs::lint_similarity_config_and_json` |  | done |
| internal/cli | TestProjectInstall | ported | `install` | `install::tests::cli::project_install` |  | done |
| internal/cli | TestProjectInstallConfig | ported | `install` | `install::tests::cli::project_install_config` |  | done |
| internal/cli | TestProjectInstallDefaultConfig | ported | `install` | `install::tests::cli::project_install_default_config` | AD-9: defaults are recorded `Seeded`, so `--force` keeps the seeded and user values instead of refilling them | done |
| internal/cli | TestProjectInstallHeadNotStale | ported | `install` | `install::tests::cli::project_install_head_not_stale` |  | done |
| internal/cli | TestProjectInstallNeedsProject | ported | `henia-cli` | `tests/cli.rs::project_install_needs_project` | the error comes from locating henia.toml through `Host::find_config` before any install input exists | done |
| internal/cli | TestProjectSyncInstalls | ported | `install` | `install::tests::cli::project_sync_installs` |  | done |
| internal/cli | TestProjectTargets | ported | `install` | `install::tests::cli::project_targets` |  | done |
| internal/cli | TestQueryGroupCellLabels | ported | `henia-cli` | `tests/read.rs::query_group_cell_labels` |  | done |
| internal/cli | TestQueryGroupOutput | ported | `henia-cli` | `tests/read.rs::query_group_output` |  | done |
| internal/cli | TestQueryModelAcceptsRepoID | ported | `similarity` | `tests/similarity.rs::query_model_accepts_repo_id` | HRS-015: `similarity::model_dir` owns the `--model` and `SemanticSettings.model` selection | done |
| internal/cli | TestQueryPathCollects | ported | `henia-cli` | `tests/read.rs::query_path_collects` |  | done |
| internal/cli | TestQueryPathMessages | ported | `henia-cli` | `tests/read.rs::query_path_messages` |  | done |
| internal/cli | TestQueryPathSkillGrouping | ported | `henia-cli` | `tests/read.rs::query_path_skill_grouping` |  | done |
| internal/cli | TestQuerySortKeepsRowsDifferingInSortVariable | ported | `henia-cli` | `tests/read.rs::query_sort_keeps_rows_differing_in_sort_variable` |  | done |
| internal/cli | TestQuerySortOrder | ported | `henia-cli` | `tests/read.rs::query_sort_order` |  | done |
| internal/cli | TestQuerySortReader | ported | `henia-cli` | `tests/read.rs::query_sort_reader` |  | done |
| internal/cli | TestStaleHead | ported | `install` | `install::tests::cli::stale_head` |  | done |

## internal/components

| Package | Go test | Disposition | Rust module | Rust test | Reason | Status |
|---|---|---|---|---|---|---|
| internal/components | TestCheckAssociatedTemplates | retired | — | — | AD-4: Go `define` and `block` association; unknown-field checks the whole minijinja template (HRS-031) | done |
| internal/components | TestCheckBodies | ported | `component` | `component::tests::check_bodies` |  | done |
| internal/components | TestCheckCalls | ported | `component` | `component::tests::check_calls` |  | done |
| internal/components | TestCheckRemovedLayout | ported | `component` | `component::tests::check_removed_layout` |  | done |
| internal/components | TestCheckReportsUnusedComponents | ported | `component` | `component::tests::check_reports_unused_components` |  | done |
| internal/components | TestCheckTemplates | ported | `component` | `component::tests::check_templates` | AD-4: minijinja undeclared variables (HRS-031) | done |
| internal/components | TestExpandDiagnostics | ported | `component` | `component::tests::expand_diagnostics` |  | done |
| internal/components | TestExpandDocument | ported | `component` | `component::tests::expand_document` |  | done |
| internal/components | TestExpandDocumentsExpandsEachUnitWithItsOwnValues | ported | `component` | `component::tests::expand_documents_expands_each_unit_with_its_own_values` |  | done |
| internal/components | TestExpandDocumentsGraftsIncludedSection | ported | `component` | `component::tests::expand_documents_grafts_included_section` |  | done |
| internal/components | TestExpandDocumentsIncludeAnchorAfterDirectiveAndRule | ported | `component` | `component::tests::expand_documents_include_anchor_after_directive_and_rule` |  | done |
| internal/components | TestExpandDocumentsIncludeDiagnostics | ported | `component` | `component::tests::expand_documents_include_diagnostics` |  | done |
| internal/components | TestExpandDocumentsIncludeSectionSpansExpandedWrapper | ported | `component` | `component::tests::expand_documents_include_section_spans_expanded_wrapper` |  | done |
| internal/components | TestExpandDocumentsIncludesThroughSuppliedResolver | ported | `component` | `component::tests::expand_documents_includes_through_supplied_resolver` |  | done |
| internal/components | TestExpandDocumentsIncludesUniqueCrossPackageSkill | ported | `component` | `component::tests::expand_documents_includes_unique_cross_package_skill` |  | done |
| internal/components | TestExpandDocumentsReportsIncludeCycle | ported | `component` | `component::tests::expand_documents_reports_include_cycle` |  | done |
| internal/components | TestExpandKeepsInlineContent | ported | `component` | `component::tests::expand_keeps_inline_content` |  | done |
| internal/components | TestExpandValidatesFinalChildren | ported | `component` | `component::tests::expand_validates_final_children` |  | done |
| internal/components | TestListOfSlotCoercesWhitespaceSeparatedItems | ported | `component` | `component::tests::list_of_slot_coerces_whitespace_separated_items` |  | done |
| internal/components | TestLoadReadsRootContainingGlobMeta | ported | `component` | `component::tests::load_reads_root_containing_glob_meta` |  | done |
| internal/components | TestLoadShadowsUserAndReservesBuiltinNames | ported | `component` | `component::tests::load_shadows_user_and_reserves_builtin_names` |  | done |
| internal/components | TestLoadSkipsEmptyRoots | ported | `component` | `component::tests::load_skips_empty_roots` |  | done |
| internal/components | TestScalarCoercionAppliesMatches | ported | `component` | `component::tests::scalar_coercion_applies_matches` |  | done |

## internal/config

| Package | Go test | Disposition | Rust module | Rust test | Reason | Status |
|---|---|---|---|---|---|---|
| internal/config | TestBuildOnlyConfigKeepsProfiles | ported | `config` | `config::tests::build_only_config_keeps_profiles` |  | done |
| internal/config | TestConfigDataReplacesArraysAcrossLayers | ported | `config` | `config::tests::config_data_replaces_arrays_across_layers` |  | done |
| internal/config | TestExplicitHarnessKeepsItsPreset | ported | `config` | `config::tests::explicit_harness_keeps_its_preset` |  | done |
| internal/config | TestFindRejectsTwoProjectConfigs | ported | `host` | `host::tests::find_rejects_two_project_configs` | AD-14: finding henia.toml is a host effect | done |
| internal/config | TestHarnessConfigErrors | ported | `config` | `config::tests::harness_config_errors` |  | done |
| internal/config | TestHarnessTablesResolveStatusLineAgainstTheirFile | ported | `config` | `config::tests::harness_tables_resolve_status_line_against_their_file` |  | done |
| internal/config | TestHarnessesRejectsUnknownKeys | ported | `config` | `config::tests::harnesses_rejects_unknown_keys` |  | done |
| internal/config | TestInstallHeniaSkill | ported | `config` | `config::tests::install_henia_skill` |  | done |
| internal/config | TestLayeredConfigPreservesFalseAndMergesTables | ported | `config` | `config::tests::layered_config_preserves_false_and_merges_tables` |  | done |
| internal/config | TestLinksResourcesLayersTheLocalFileOverThePackage | ported | `config` | `config::tests::links_resources_layers_the_local_file_over_the_package` |  | done |
| internal/config | TestLoadConfig | ported | `config` | `config::tests::load_config` |  | done |
| internal/config | TestLoadConfigMissing | ported | `host` | `host::tests::load_config_missing` | AD-14: finding henia.toml is a host effect | done |
| internal/config | TestLocalHarnessOverProjectWithoutHarness | ported | `config` | `config::tests::local_harness_over_project_without_harness` |  | done |
| internal/config | TestPerTypeProfilesValidateAtLoad | ported | `profile` | `profile::tests::per_type_profiles_validate_at_load` | HRS-011: harness tables parse to profiles in `profile::HarnessConfig::try_from` | done |
| internal/config | TestPresetDirectivesSurviveACustomProfile | ported | `config` | `config::tests::preset_directives_survive_a_custom_profile` |  | done |
| internal/config | TestProfileExtendedArraysKeepEveryLayersItemsOnce | ported | `config` | `config::tests::profile_extended_arrays_keep_every_layers_items_once` |  | done |
| internal/config | TestRuleConfigRejectsUnknownKeys | ported | `config` | `config::tests::rule_config_rejects_unknown_keys` |  | done |
| internal/config | TestSemanticModelAndModelPathConflict | ported | `config` | `config::tests::semantic_model_and_model_path_conflict` |  | done |
| internal/config | TestSemanticModelPathExpansion | ported | `config` | `config::tests::semantic_model_path_expansion` |  | done |
| internal/config | TestSemanticModelPathFollowsDeclaringLayer | ported | `config` | `config::tests::semantic_model_path_follows_declaring_layer` |  | done |
| internal/config | TestSemanticModelSourceFollowsLatestLayer | ported | `config` | `config::tests::semantic_model_source_follows_latest_layer` |  | done |
| internal/config | TestSlotOptions | ported | `config` | `config::tests::slot_options` |  | done |
| internal/config | TestSlotOptionsLocalLayerUsesEitherSpelling | ported | `config` | `config::tests::slot_options_local_layer_uses_either_spelling` |  | done |
| internal/config | TestSlotOptionsNestedTables | ported | `config` | `config::tests::slot_options_nested_tables` |  | done |
| internal/config | TestSlotOptionsRejectsBothSpellingsInOneLayer | ported | `config` | `config::tests::slot_options_rejects_both_spellings_in_one_layer` |  | done |
| internal/config | TestSlotOptionsRejectsUnknownOption | ported | `config` | `config::tests::slot_options_rejects_unknown_option` |  | done |
| internal/config | TestStatusLineResolvesAndReplacesPerLayer | ported | `config` | `config::tests::status_line_resolves_and_replaces_per_layer` |  | done |
| internal/config | TestUserFilesResolveInTheUserLayerForHomeInstalls | ported | `config` | `config::tests::user_files_resolve_in_the_user_layer_for_home_installs` |  | done |
| internal/config | TestUserFilesStayOutOfProjectBuilds | ported | `config` | `config::tests::user_files_stay_out_of_project_builds` |  | done |
| internal/config | TestUserLocalLayersOverTheUserConfig | ported | `config` | `config::tests::user_local_layers_over_the_user_config` |  | done |

## internal/deps

| Package | Go test | Disposition | Rust module | Rust test | Reason | Status |
|---|---|---|---|---|---|---|
| internal/deps | TestForgeDependencies | ported | `deps` | `deps::tests::forge_dependencies` | ND-B1: phora.toml may omit `host` for GitHub, phora's default | done |
| internal/deps | TestForgeShorthands | ported | `deps` | `deps::tests::forge_shorthands` |  | done |
| internal/deps | TestLocalOverridesAndLink | ported | `deps` | `deps::tests::local_overrides_and_link` |  | done |
| internal/deps | TestMergeLockKeepsOverriddenEntries | ported | `deps` | `deps::tests::merge_lock_keeps_overridden_entries` |  | done |
| internal/deps | TestPhoraFetchesPinnedRelease | ported | `host` | `host::tests::phora_fetches_pinned_release` |  | done |
| internal/deps | TestPhoraPrefersCompliantPath | ported | `host` | `host::tests::phora_prefers_compliant_path` |  | done |
| internal/deps | TestPhoraRejectsChecksumMismatch | ported | `host` | `host::tests::phora_rejects_checksum_mismatch` |  | done |
| internal/deps | TestPhoraUnsupportedPlatform | ported | `host` | `host::tests::phora_unsupported_platform` |  | done |
| internal/deps | TestPinnedRelease | ported | `host` | `host::tests::pinned_release` |  | done |
| internal/deps | TestSyncKeepsTransitivePinsAtTheirLockedCommit | ported | `deps` | `deps::tests::sync_keeps_transitive_pins_at_their_locked_commit` |  | done |
| internal/deps | TestSyncLinkedPackageGainingResourcesLeavesItsCheckoutAlone | ported | `deps` | `deps::tests::sync_linked_package_gaining_resources_leaves_its_checkout_alone` |  | done |
| internal/deps | TestSyncPlacesPackageResourcesInsideTheirSkill | ported | `deps` | `deps::tests::sync_places_package_resources_inside_their_skill` |  | done |
| internal/deps | TestTransitivePassesThrough | ported | `deps` | `deps::tests::transitive_passes_through` |  | done |
| internal/deps | TestUpdatePastAStaleStoreThatDeclaresADependencyDifferently | ported | `deps` | `deps::tests::update_past_a_stale_store_that_declares_a_dependency_differently` |  | done |

## internal/library

| Package | Go test | Disposition | Rust module | Rust test | Reason | Status |
|---|---|---|---|---|---|---|
| internal/library | TestAddresses | ported | `library` | `library::tests::addresses` |  | done |
| internal/library | TestCorpus | ported | `library` | `library::tests::corpus` | reference targets (`$b`, `henia show c#x`) land with HRS-010 | done |
| internal/library | TestCountsAuthored | ported | `library` | `library::tests::counts_authored` |  | done |
| internal/library | TestCountsDependencyStub | ported | `library` | `library::tests::counts_dependency_stub` |  | done |
| internal/library | TestCountsEmptyBody | ported | `library` | `library::tests::counts_empty_body` |  | done |
| internal/library | TestCountsMalformedFrontmatter | ported | `library` | `library::tests::counts_malformed_frontmatter` |  | done |
| internal/library | TestCountsMalformedFrontmatterCRLF | ported | `library` | `library::tests::counts_malformed_frontmatter_crlf` |  | done |
| internal/library | TestCountsMalformedFrontmatterClosedAtEOF | ported | `library` | `library::tests::counts_malformed_frontmatter_closed_at_eof` |  | done |
| internal/library | TestCountsRendered | ported | `library` | `library::tests::counts_rendered` |  | done |
| internal/library | TestDependencyPackages | ported | `library` | `library::tests::dependency_packages` | HRS-008: package-config detection ported as `slots::tests::dependency_package_config` (a configured dependency's provide selects its skill, a project repeat counts once, a broken henia.toml is invalid at `<package>/henia.toml`); another project's store staying invisible moves to HRS-022, CLI package discovery, as no library seam lists `<data>/packages/<store key>` | done |
| internal/library | TestDirectiveBooleanAttributeTypedByDeclaration | ported | `component` | `component::tests::directive_boolean_attribute_typed_by_declaration` | needs component declarations (HRS-009) | done |
| internal/library | TestDirectiveNumberAndListAttributesTypedByDeclaration | ported | `component` | `component::tests::directive_number_and_list_attributes_typed_by_declaration` | needs component declarations (HRS-009) | done |
| internal/library | TestDocumentsIDKeysSkillOnlyByID | ported | `library` | `library::tests::documents_id_keys_skill_only_by_id` |  | done |
| internal/library | TestDocumentsNameReplacesDirectoryKey | ported | `library` | `library::tests::documents_name_replaces_directory_key` |  | done |
| internal/library | TestEnsureGitignoreKeepsExisting | ported | `host` | `host::tests::ensure_gitignore_keeps_existing` |  | done |
| internal/library | TestGlobalPackageShadowedByDependency | ported | `library` | `library::tests::global_package_shadowed_by_dependency` |  | done |
| internal/library | TestLinkResourcesLinksDeclaredResourcesOutOfGit | ported | `host` | `host::tests::link_resources_links_declared_resources_out_of_git` |  | done |
| internal/library | TestPackageFileMapsAMissingResourceToItsSource | ported | `library` | `library::tests::package_file_maps_a_missing_resource_to_its_source` |  | done |
| internal/library | TestPackageResourcesResolveThroughTheirLinks | ported | `library` | `library::tests::package_resources_resolve_through_their_links` |  | done |
| internal/library | TestPruneStoresRemovesOnlyStoresNothingUsed | ported | `host` | `host::tests::prune_stores_removes_only_stores_nothing_used` |  | done |
| internal/library | TestResolve | ported | `library` | `library::tests::resolve` |  | done |
| internal/library | TestResourcePath | ported | `library` | `library::tests::resource_path` |  | done |
| internal/library | TestResources | ported | `library` | `library::tests::resources` |  | done |
| internal/library | TestResourcesCollapse | ported | `library` | `library::tests::resources_collapse` |  | done |
| internal/library | TestStoreKeyFollowsTheLock | ported | `library` | `library::tests::store_key_follows_the_lock` |  | done |
| internal/library | TestStoreKeyIsSharedByCheckoutsOfOneLock | ported | `library` | `library::tests::store_key_is_shared_by_checkouts_of_one_lock` |  | done |
| internal/library | TestStoreKeyOfAPathDependencyStaysWithTheCheckout | ported | `library` | `library::tests::store_key_of_a_path_dependency_stays_with_the_checkout` |  | done |
| internal/library | TestStoreKeyOfAProjectWithoutDependenciesStaysWithTheCheckout | ported | `library` | `library::tests::store_key_of_a_project_without_dependencies_stays_with_the_checkout` |  | done |

## internal/lint

| Package | Go test | Disposition | Rust module | Rust test | Reason | Status |
|---|---|---|---|---|---|---|
| internal/lint | TestBodyTemplates | ported | `lint` | `lint::tests::body_templates` |  | done |
| internal/lint | TestConfigChecksOnlyHarnessesThatBuildConfig | ported | `lint` | `lint::tests::config_checks_only_harnesses_that_build_config` |  | done |
| internal/lint | TestConfigKeysLocateInPrecedenceOrder | ported | `lint` | `lint::tests::config_keys_locate_in_precedence_order` |  | done |
| internal/lint | TestConfigRenderFailureIsInvalid | ported | `lint` | `lint::tests::config_render_failure_is_invalid` |  | done |
| internal/lint | TestConfigRulesCanBeDisabled | ported | `lint` | `lint::tests::config_rules_can_be_disabled` |  | done |
| internal/lint | TestConfigSchemaAndUnusedInputsArePerHarness | ported | `lint` | `lint::tests::config_schema_and_unused_inputs_are_per_harness` |  | done |
| internal/lint | TestConfigurationAndFailures | ported | `lint` | `lint::tests::configuration_and_failures` | the missing-path case is `tests/read.rs::configuration_and_failures` (henia-cli, HRS-021), whose path arguments name documents | done |
| internal/lint | TestConfiguredProvidersAreLinted | ported | `lint` | `lint::tests::configured_providers_are_linted` |  | done |
| internal/lint | TestDependencyAndBuiltinReferencesResolve | ported | `lint` | `lint::tests::dependency_and_builtin_references_resolve` |  | done |
| internal/lint | TestDependencyProvidersCountForDeclaredSlots | ported | `lint` | `lint::tests::dependency_providers_count_for_declared_slots` |  | done |
| internal/lint | TestDependencySlotDeclarationsCount | ported | `lint` | `lint::tests::dependency_slot_declarations_count` |  | done |
| internal/lint | TestDistinctDiagnosticsAtOnePositionSurvive | ported | `lint` | `lint::tests::distinct_diagnostics_at_one_position_survive` |  | done |
| internal/lint | TestDuplicateContentRetainsLinkDestinations | retired | — | — | AD-9: satz `std/duplicates` owns duplicate-content (Lint layers) | done |
| internal/lint | TestDuplicateContentThresholdAndLiteralContexts | retired | — | — | AD-9: satz `std/duplicates` owns duplicate-content (Lint layers) | done |
| internal/lint | TestDuplicateDirectiveContentAndRelatedLocations | retired | — | — | AD-9: satz `std/duplicates` owns duplicate-content (Lint layers) | done |
| internal/lint | TestDuplicateNamesAndCrossFileContent | ported | `lint` | `lint::tests::duplicate_names_and_cross_file_content` |  | done |
| internal/lint | TestEmptyHeadingsAreIgnored | ported | `lint` | `lint::tests::empty_headings_are_ignored` |  | done |
| internal/lint | TestExpandedStageComponentDiagnostics | ported | `lint` | `lint::tests::expanded_stage_component_diagnostics` |  | done |
| internal/lint | TestExpandedStageRulesSeeComponentOutput | ported | `lint` | `lint::tests::expanded_stage_rules_see_component_output` |  | done |
| internal/lint | TestGitIgnoredPathsAreSkipped | ported | `host` | `host::tests::git_ignored_paths_are_skipped` | path collection is `host::System::walk` plus the CLI's path arguments (AD-14), not lint over a `Library` | done |
| internal/lint | TestGroupedModuleRuleReportsUnreferencedSkill | ported | `lint` | `lint::tests::grouped_module_rule_reports_unreferenced_skill` |  | done |
| internal/lint | TestGroupedRuleLocatesCollectedCaptureWithConfiguredThreshold | ported | `lint` | `lint::tests::grouped_rule_locates_collected_capture_with_configured_threshold` |  | done |
| internal/lint | TestHeadingReferences | ported | `lint` | `lint::tests::heading_references` |  | done |
| internal/lint | TestHybridHeadRendersWithHarnessDirectives | ported | `lint` | `lint::tests::hybrid_head_renders_with_harness_directives` |  | done |
| internal/lint | TestHybridHeadSizeIsCheckedPerHarness | ported | `lint` | `lint::tests::hybrid_head_size_is_checked_per_harness` |  | done |
| internal/lint | TestIncludedDependencyErrorsSurface | ported | `lint` | `lint::tests::included_dependency_errors_surface` |  | done |
| internal/lint | TestInlineRules | ported | `lint` | `lint::tests::inline_rules` |  | done |
| internal/lint | TestInvalidRules | ported | `lint` | `lint::tests::invalid_rules` |  | done |
| internal/lint | TestKnownValuesArePackageWide | ported | `lint` | `lint::tests::known_values_are_package_wide` |  | done |
| internal/lint | TestLexicalParagraphs | retired | — | — | AD-9: satz `similarity` owns lexical scoring (INV-4) | done |
| internal/lint | TestLexicalThresholdsAndDisabling | ported | `lint` | `lint::tests::lexical_thresholds_and_disabling` |  | done |
| internal/lint | TestLinkedLeavesAreLinted | ported | `host` | `host::tests::linked_leaves_are_linted` | path collection is `host::System::walk` plus the CLI's path arguments (AD-14), not lint over a `Library` | done |
| internal/lint | TestLintExpandsDependenciesWithTheirHarnesses | ported | `lint` | `lint::tests::lint_expands_dependencies_with_their_harnesses` |  | done |
| internal/lint | TestLintResolvesIncludesAsBuild | ported | `lint` | `lint::tests::lint_resolves_includes_as_build` |  | done |
| internal/lint | TestMCPHeadersTakeOnlyFormsEveryHarnessCarries | ported | `lint` | `lint::tests::mcp_headers_take_only_forms_every_harness_carries` |  | done |
| internal/lint | TestMCPTransportNeedsExactlyOneOfCommandAndURL | ported | `lint` | `lint::tests::mcp_transport_needs_exactly_one_of_command_and_url` |  | done |
| internal/lint | TestModulesCompose | ported | `lint` | `lint::tests::modules_compose` |  | done |
| internal/lint | TestReferencesResolveAndExamplesAreIgnored | ported | `lint` | `lint::tests::references_resolve_and_examples_are_ignored` |  | done |
| internal/lint | TestRenderedPositionsFollowItemOrigins | ported | `lint` | `lint::tests::rendered_positions_follow_item_origins` |  | done |
| internal/lint | TestRenderedReferencesComeFromRenderedBodies | ported | `lint` | `lint::tests::rendered_references_come_from_rendered_bodies` |  | done |
| internal/lint | TestRenderedSkillReferencesFollowHarnessSyntax | ported | `lint` | `lint::tests::rendered_skill_references_follow_harness_syntax` |  | done |
| internal/lint | TestRenderedSkillSyntaxYieldsToResolvingCommand | ported | `lint` | `lint::tests::rendered_skill_syntax_yields_to_resolving_command` |  | done |
| internal/lint | TestRenderedStageCoversOnlyConfiguredHarnessesAndFullHybridBodies | ported | `lint` | `lint::tests::rendered_stage_covers_only_configured_harnesses_and_full_hybrid_bodies` |  | done |
| internal/lint | TestRenderedStageUsesHarnessRendering | ported | `lint` | `lint::tests::rendered_stage_uses_harness_rendering` |  | done |
| internal/lint | TestRuleWithoutStageFailsLintTest | ported | `lint` | `lint::tests::rule_without_stage_fails_lint_test` |  | done |
| internal/lint | TestRulesAndPositions | ported | `lint` | `lint::tests::rules_and_positions` |  | done |
| internal/lint | TestSemanticHubModel | ported | `lint` | `lint::tests::semantic_hub_model` |  | done |
| internal/lint | TestSemanticLocalModel | ported | `lint` | `lint::tests::semantic_local_model` |  | done |
| internal/lint | TestSemanticModelLoading | ported | `lint` | `lint::tests::semantic_model_loading` |  | done |
| internal/lint | TestShownSectionLinks | ported | `lint` | `lint::tests::shown_section_links` |  | done |
| internal/lint | TestSkillDisablesRule | ported | `lint` | `lint::tests::skill_disables_rule` |  | done |
| internal/lint | TestSlotAttributesFollowSlotTypes | ported | `lint` | `lint::tests::slot_attributes_follow_slot_types` |  | done |
| internal/lint | TestSourceStageComponentDiagnostics | ported | `lint` | `lint::tests::source_stage_component_diagnostics` |  | done |
| internal/lint | TestStdlibExamples | ported | `lint` | `lint::tests::stdlib_examples` |  | done |
| internal/lint | TestTableRulesThroughNegation | ported | `lint` | `lint::tests::table_rules_through_negation` |  | done |
| internal/lint | TestUnusedSlotIsCheckedPerHarness | ported | `lint` | `lint::tests::unused_slot_is_checked_per_harness` |  | done |
| internal/lint | TestVendorRootYieldsNothing | ported | `henia-cli` | `tests/read.rs::vendor_root_yields_nothing` | lint's directory filter applies to a path argument itself in the CLI's path collection, while `host::System::walk` exempts its root (AD-14); nothing collected is an error, exit 2 (AD-12) | done |
| internal/lint | TestWalkLintsArtifactsAndSkillResources | ported | `lint` | `lint::tests::walk_lints_artifacts_and_skill_resources` | the library-membership half; the explicit-document half is `tests/read.rs::walk_lints_artifacts_and_skill_resources` (henia-cli, HRS-021), whose path arguments name documents | done |

## internal/markup

| Package | Go test | Disposition | Rust module | Rust test | Reason | Status |
|---|---|---|---|---|---|---|
| internal/markup | TestConcurrentParsesKeepTheirOwnErrors | retired | — | — | AD-9: satz `markdown` owns parsing, rendering and writing (INV-4) | done |
| internal/markup | TestGraftedSubtreeKeepsOriginAndBacktrace | retired | — | — | AD-9: satz `markdown` owns parsing, rendering and writing (INV-4) | done |
| internal/markup | TestInvalidLeafAttributes | retired | — | — | AD-9: satz `markdown` owns parsing, rendering and writing (INV-4) | done |
| internal/markup | TestInvalidMarkup | retired | — | — | AD-9: satz `markdown` owns parsing, rendering and writing (INV-4) | done |
| internal/markup | TestLeafInsideContainerKeepsItsClose | retired | — | — | AD-9: satz `markdown` owns parsing, rendering and writing (INV-4) | done |
| internal/markup | TestParseAgreesWithTreeOnBlocks | retired | — | — | AD-9: satz `markdown` owns parsing, rendering and writing (INV-4) | done |
| internal/markup | TestParseKeepsTablesWhole | retired | — | — | AD-9: satz `markdown` owns parsing, rendering and writing (INV-4) | done |
| internal/markup | TestParseOwnsItsSource | retired | — | — | AD-9: satz `markdown` owns parsing, rendering and writing (INV-4) | done |
| internal/markup | TestParseUnclosedEmptyDirectiveInItem | retired | — | — | AD-9: satz `markdown` owns parsing, rendering and writing (INV-4) | done |
| internal/markup | TestParseWritesEdgeInputsVerbatim | retired | — | — | AD-9: satz `markdown` owns parsing, rendering and writing (INV-4) | done |
| internal/markup | TestPlainTree | retired | — | — | AD-9: satz `markdown` owns parsing, rendering and writing (INV-4) | done |
| internal/markup | TestRender | retired | — | — | AD-9: satz `markdown` owns parsing, rendering and writing (INV-4) | done |
| internal/markup | TestRenderDocument | retired | — | — | AD-9: satz `markdown` owns parsing, rendering and writing (INV-4) | done |
| internal/markup | TestRenderUnlabeledLeaf | retired | — | — | AD-9: satz `markdown` owns parsing, rendering and writing (INV-4) | done |
| internal/markup | TestSectionsIgnoreRuleAfterDirectiveClose | retired | — | — | AD-9: satz `markdown` owns parsing, rendering and writing (INV-4) | done |
| internal/markup | TestTree | retired | — | — | AD-9: satz `markdown` owns parsing, rendering and writing (INV-4) | done |
| internal/markup | TestTreeAnchorsMatchSections | retired | — | — | AD-9: satz `markdown` owns parsing, rendering and writing (INV-4) | done |
| internal/markup | TestTreeDirectiveSyntax | retired | — | — | AD-9: satz `markdown` owns parsing, rendering and writing (INV-4) | done |
| internal/markup | TestTreeInlineCode | retired | — | — | AD-9: satz `markdown` owns parsing, rendering and writing (INV-4) | done |
| internal/markup | TestTreeKeepsEveryBlock | retired | — | — | AD-9: satz `markdown` owns parsing, rendering and writing (INV-4) | done |
| internal/markup | TestTreeLabelsResolveReferenceLinks | retired | — | — | AD-9: satz `markdown` owns parsing, rendering and writing (INV-4) | done |
| internal/markup | TestTreeLinkSpansCodeSpanLabels | retired | — | — | AD-9: satz `markdown` owns parsing, rendering and writing (INV-4) | done |
| internal/markup | TestTreePlacesExtraElements | retired | — | — | AD-9: satz `markdown` owns parsing, rendering and writing (INV-4) | done |
| internal/markup | TestTreeReportsEveryDirectiveError | retired | — | — | AD-9: satz `markdown` owns parsing, rendering and writing (INV-4) | done |
| internal/markup | TestTreeSectionsInsideDirectives | retired | — | — | AD-9: satz `markdown` owns parsing, rendering and writing (INV-4) | done |
| internal/markup | TestTreeTableRowsAndCells | retired | — | — | AD-9: satz `markdown` owns parsing, rendering and writing (INV-4) | done |
| internal/markup | TestTreeUnclosedEmptyDirectiveInItem | retired | — | — | AD-9: satz `markdown` owns parsing, rendering and writing (INV-4) | done |
| internal/markup | TestUnwrap | retired | — | — | AD-9: satz `markdown` owns parsing, rendering and writing (INV-4) | done |
| internal/markup | TestUnwrapDocument | retired | — | — | AD-9: satz `markdown` owns parsing, rendering and writing (INV-4) | done |
| internal/markup | TestWriteCanonicalFenceLengths | retired | — | — | AD-9: satz `markdown` owns parsing, rendering and writing (INV-4) | done |
| internal/markup | TestWriteCanonicalFencesInsideSections | retired | — | — | AD-9: satz `markdown` owns parsing, rendering and writing (INV-4) | done |
| internal/markup | TestWriteChangedSetextHeadingKeepsUnderline | retired | — | — | AD-9: satz `markdown` owns parsing, rendering and writing (INV-4) | done |
| internal/markup | TestWriteDocumentBuiltOutsideMarkup | retired | — | — | AD-9: satz `markdown` owns parsing, rendering and writing (INV-4) | done |
| internal/markup | TestWriteInlineChildrenKeepTheirText | retired | — | — | AD-9: satz `markdown` owns parsing, rendering and writing (INV-4) | done |
| internal/markup | TestWriteInsertsGeneratedChildren | retired | — | — | AD-9: satz `markdown` owns parsing, rendering and writing (INV-4) | done |
| internal/markup | TestWriteItemsOwnTheirSyntax | retired | — | — | AD-9: satz `markdown` owns parsing, rendering and writing (INV-4) | done |
| internal/markup | TestWriteMovedHTMLKeepsClosingLine | retired | — | — | AD-9: satz `markdown` owns parsing, rendering and writing (INV-4) | done |
| internal/markup | TestWriteReplacementsTakeTheirAnchorsPosition | retired | — | — | AD-9: satz `markdown` owns parsing, rendering and writing (INV-4) | done |
| internal/markup | TestWriteSerializesMutatedTree | retired | — | — | AD-9: satz `markdown` owns parsing, rendering and writing (INV-4) | done |
| internal/markup | TestWriteUnchangedIsVerbatim | retired | — | — | AD-9: satz `markdown` owns parsing, rendering and writing (INV-4) | done |

## internal/pattern

| Package | Go test | Disposition | Rust module | Rust test | Reason | Status |
|---|---|---|---|---|---|---|
| internal/pattern | TestCaptureRejected | retired | — | — | AD-9: satz `query` owns tq (INV-4) | done |
| internal/pattern | TestCaptureRows | retired | — | — | AD-9: satz `query` owns tq (INV-4) | done |
| internal/pattern | TestDataRowsAndTableRowsStayApart | retired | — | — | AD-9: satz `query` owns tq (INV-4) | done |
| internal/pattern | TestDeclaredNumberLevelComparesByValue | retired | — | — | AD-9: satz `query` owns tq (INV-4) | done |
| internal/pattern | TestEnvironment | retired | — | — | AD-9: satz `query` owns tq (INV-4) | done |
| internal/pattern | TestExplainPointsAtOffset | retired | — | — | AD-9: satz `query` owns tq (INV-4) | done |
| internal/pattern | TestGroupEvaluation | retired | — | — | AD-9: satz `query` owns tq (INV-4) | done |
| internal/pattern | TestGroupReader | retired | — | — | AD-9: satz `query` owns tq (INV-4) | done |
| internal/pattern | TestGroupSkipsNonFiniteOperands | retired | — | — | AD-9: satz `query` owns tq (INV-4) | done |
| internal/pattern | TestHeadingLevelAcceptsIntegralDecimal | retired | — | — | AD-9: satz `query` owns tq (INV-4) | done |
| internal/pattern | TestImpossibleIgnoresOptionalMembers | retired | — | — | AD-9: satz `query` owns tq (INV-4) | done |
| internal/pattern | TestNegationConnectsPatterns | retired | — | — | AD-9: satz `query` owns tq (INV-4) | done |
| internal/pattern | TestNegationJoinsBothMembers | retired | — | — | AD-9: satz `query` owns tq (INV-4) | done |
| internal/pattern | TestNegationThatConnectsNothingFails | retired | — | — | AD-9: satz `query` owns tq (INV-4) | done |
| internal/pattern | TestOptionalBindingAfterRequiredSiblingParses | retired | — | — | AD-9: satz `query` owns tq (INV-4) | done |
| internal/pattern | TestOptionalBindingJoinsRequiredBinder | retired | — | — | AD-9: satz `query` owns tq (INV-4) | done |
| internal/pattern | TestOptionalBindingWithoutRequiredBinderFails | retired | — | — | AD-9: satz `query` owns tq (INV-4) | done |
| internal/pattern | TestOptionalRelationTargetFallsBackPerRow | retired | — | — | AD-9: satz `query` owns tq (INV-4) | done |
| internal/pattern | TestOptionalSiblingFallsBackPerRow | retired | — | — | AD-9: satz `query` owns tq (INV-4) | done |
| internal/pattern | TestReachIDs | retired | — | — | AD-9: satz `query` owns tq (INV-4) | done |
| internal/pattern | TestReadErrors | retired | — | — | AD-9: satz `query` owns tq (INV-4) | done |
| internal/pattern | TestReadModule | retired | — | — | AD-9: satz `query` owns tq (INV-4) | done |
| internal/pattern | TestReadModuleErrors | retired | — | — | AD-9: satz `query` owns tq (INV-4) | done |
| internal/pattern | TestReadTopLevelRepeatHint | retired | — | — | AD-9: satz `query` owns tq (INV-4) | done |
| internal/pattern | TestRuleRowsDifferByPrintedVariables | retired | — | — | AD-9: satz `query` owns tq (INV-4) | done |
| internal/pattern | TestRun | retired | — | — | AD-9: satz `query` owns tq (INV-4) | done |
| internal/pattern | TestScoreCapture | retired | — | — | AD-9: satz `query` owns tq (INV-4) | done |
| internal/pattern | TestScoreIsNotAVariable | retired | — | — | AD-9: satz `query` owns tq (INV-4) | done |
| internal/pattern | TestSimilar | retired | — | — | AD-9: satz `query` owns tq (INV-4) | done |
| internal/pattern | TestSortByValueCapture | retired | — | — | AD-9: satz `query` owns tq (INV-4) | done |
| internal/pattern | TestSubmatchErrors | retired | — | — | AD-9: satz `query` owns tq (INV-4) | done |
| internal/pattern | TestSubmatchesBindVariables | retired | — | — | AD-9: satz `query` owns tq (INV-4) | done |
| internal/pattern | TestTableCellLines | retired | — | — | AD-9: satz `query` owns tq (INV-4) | done |
| internal/pattern | TestTableKeys | retired | — | — | AD-9: satz `query` owns tq (INV-4) | done |
| internal/pattern | TestTableRowsAndCells | retired | — | — | AD-9: satz `query` owns tq (INV-4) | done |
| internal/pattern | TestTopLevelOptionalBoundedByMaxBindings | retired | — | — | AD-9: satz `query` owns tq (INV-4) | done |
| internal/pattern | TestTopLevelOptionalLeftJoins | retired | — | — | AD-9: satz `query` owns tq (INV-4) | done |
| internal/pattern | TestTopLevelOptionalReaderRules | retired | — | — | AD-9: satz `query` owns tq (INV-4) | done |
| internal/pattern | TestUndeclaredLevelKeepsStringSemantics | retired | — | — | AD-9: satz `query` owns tq (INV-4) | done |

## internal/pipeline

| Package | Go test | Disposition | Rust module | Rust test | Reason | Status |
|---|---|---|---|---|---|---|
| internal/pipeline | TestTransformerProfiles | ported | `build` | `build::tests::pipeline::transformer_profiles` | the per-type profile reaching preloads ports with preload projection (HRS-013) | done |

## internal/preload

| Package | Go test | Disposition | Rust module | Rust test | Reason | Status |
|---|---|---|---|---|---|---|
| internal/preload | TestCheck | ported | `preload` | `preload::tests::check` |  | done |
| internal/preload | TestCheckConfiguredRules | ported | `preload` | `preload::tests::check_configured_rules` |  | done |
| internal/preload | TestDeclares | ported | `preload` | `preload::tests::declares` |  | done |
| internal/preload | TestExpand | ported | `runtime` | `runtime::tests::expand` | HRS-021: splicing preload output into a shown body belongs to `show` | done |
| internal/preload | TestFind | ported | `preload` | `preload::tests::find` |  | done |
| internal/preload | TestFindSpans | ported | `preload` | `preload::tests::find_spans` |  | done |
| internal/preload | TestGraphQLMutation | ported | `preload` | `preload::tests::graph_ql_mutation` |  | done |
| internal/preload | TestNewRunner | ported | `preload` | `preload::tests::new_runner` |  | done |
| internal/preload | TestPolicySettings | ported | `preload` | `preload::tests::policy_settings` |  | done |
| internal/preload | TestProject | ported | `profile` | `profile::tests::project` | HRS-012: projecting preloads for a harness belongs to `profile::project` | done |
| internal/preload | TestRunLimits | ported | `preload` | `preload::sandbox::tests::run_limits` | HRS-020: running a checked command belongs to the sandbox | done |
| internal/preload | TestRunPolicy | ported | `preload` | `preload::tests::run_policy` |  | done |
| internal/preload | TestRunPolicyTimeout | ported | `preload` | `preload::tests::run_policy_timeout` |  | done |
| internal/preload | TestRunSandbox | ported | `preload` | `preload::sandbox::tests::run_sandbox` |  | done |
| internal/preload | TestRunSkillScript | ported | `preload` | `preload::tests::run_skill_script` |  | done |
| internal/preload | TestRunWithoutPolicyAsksNoOne | ported | `preload` | `preload::tests::run_without_policy_asks_no_one` |  | done |

## internal/profile

| Package | Go test | Disposition | Rust module | Rust test | Reason | Status |
|---|---|---|---|---|---|---|
| internal/profile | TestAllSkillProfiles | ported | `profile` | `profile::tests::all_skill_profiles` |  | done |
| internal/profile | TestBundledConfigSections | ported | `profile` | `profile::tests::bundled_config_sections` |  | done |
| internal/profile | TestBundledMCPHeaders | ported | `profile` | `profile::tests::bundled_mcp_headers` |  | done |
| internal/profile | TestClaudeStatusLine | ported | `profile` | `profile::tests::claude_status_line` |  | done |
| internal/profile | TestComputedVendorMappings | ported | `profile` | `profile::tests::computed_vendor_mappings` | AD-4: embedded profiles as typed Rust | done |
| internal/profile | TestConfigDropsNilArrayItems | ported | `profile` | `profile::tests::config_drops_nil_array_items` |  | done |
| internal/profile | TestConfigExtensionsAddressNativeKeys | ported | `profile` | `profile::tests::config_extensions_address_native_keys` |  | done |
| internal/profile | TestConfigFormatsAreDeterministic | ported | `profile` | `profile::tests::config_formats_are_deterministic` |  | done |
| internal/profile | TestConfigNativeAddressesFilesByID | ported | `profile` | `profile::tests::config_native_addresses_files_by_id` |  | done |
| internal/profile | TestConfigNativeArrays | ported | `profile` | `profile::tests::config_native_arrays` |  | done |
| internal/profile | TestConfigOmitsEmptyFiles | ported | `profile` | `profile::tests::config_omits_empty_files` |  | done |
| internal/profile | TestConfigRejectsInvalidDefinitions | ported | `profile` | `profile::tests::config_rejects_invalid_definitions` |  | done |
| internal/profile | TestNativeOverridesAndUnsupportedFields | ported | `profile` | `profile::tests::native_overrides_and_unsupported_fields` |  | done |
| internal/profile | TestPiAndOmpProfiles | ported | `profile` | `profile::tests::pi_and_omp_profiles` |  | done |
| internal/profile | TestProfileRejectsInvalidExpressionsAndPaths | ported | `profile` | `profile::tests::profile_rejects_invalid_expressions_and_paths` | AD-4: minijinja expressions in profile layers | done |
| internal/profile | TestProfileRejectsNonDataAndInvalidOutputTypes | ported | `profile` | `profile::tests::profile_rejects_non_data_and_invalid_output_types` |  | done |
| internal/profile | TestProfileResolutionAndCustomExpressions | ported | `profile` | `profile::tests::profile_resolution_and_custom_expressions` | AD-4: minijinja expressions in profile layers | done |
| internal/profile | TestProfileSections | ported | `profile` | `profile::tests::profile_sections` |  | done |
| internal/profile | TestResourcesSetting | ported | `profile` | `profile::tests::resources_setting` |  | done |
| internal/profile | TestSchemaCacheNamesKeepURLsApart | ported | `host` | `host::tests::schema_cache_names_keep_urls_apart` |  | done |
| internal/profile | TestSchemaCacheRefreshesAfterTTL | ported | `host` | `host::tests::schema_cache_refreshes_after_ttl` |  | done |
| internal/profile | TestSchemaUnavailableIsReported | ported | `profile` | `profile::tests::schema_unavailable_is_reported` |  | done |
| internal/profile | TestSectionedProfileLayers | ported | `profile` | `profile::tests::sectioned_profile_layers` |  | done |

## internal/reference

| Package | Go test | Disposition | Rust module | Rust test | Reason | Status |
|---|---|---|---|---|---|---|
| internal/reference | TestParseAddress | ported | `reference` | `reference::tests::parse_address` |  | done |
| internal/reference | TestParse_AgentReference | ported | `reference` | `reference::tests::parse_agent_reference` | AD-13: backticked sigils as deprecated references | done |
| internal/reference | TestParse_AllSigilTypes | ported | `reference` | `reference::tests::parse_all_sigil_types` | AD-13: backticked sigils as deprecated references | done |
| internal/reference | TestParse_BacktickWithNonReference | ported | `reference` | `reference::tests::parse_backtick_with_non_reference` | AD-13: backticked sigils as deprecated references | done |
| internal/reference | TestParse_CommandReference | ported | `reference` | `reference::tests::parse_command_reference` | AD-13: backticked sigils as deprecated references | done |
| internal/reference | TestParse_CommandWithSubcommand | ported | `reference` | `reference::tests::parse_command_with_subcommand` | AD-13: backticked sigils as deprecated references | done |
| internal/reference | TestParse_FileReference | ported | `reference` | `reference::tests::parse_file_reference` | AD-13: backticked sigils as deprecated references | done |
| internal/reference | TestParse_FileReferenceWithPath | ported | `reference` | `reference::tests::parse_file_reference_with_path` | AD-13: backticked sigils as deprecated references | done |
| internal/reference | TestParse_HashNeedsAPath | ported | `reference` | `reference::tests::parse_hash_needs_a_path` | AD-13: backticked sigils as deprecated references | done |
| internal/reference | TestParse_IgnoresReferencesOutsideBackticks | ported | `reference` | `reference::tests::parse_ignores_references_outside_backticks` | AD-13: backticked sigils as deprecated references | done |
| internal/reference | TestParse_IgnoresVariablesAndPaths | ported | `reference` | `reference::tests::parse_ignores_variables_and_paths` | AD-13: backticked sigils as deprecated references | done |
| internal/reference | TestParse_MalformedReference_EmptySigil | ported | `reference` | `reference::tests::parse_malformed_reference_empty_sigil` | AD-13: backticked sigils as deprecated references | done |
| internal/reference | TestParse_MalformedReference_SigilWithSpace | ported | `reference` | `reference::tests::parse_malformed_reference_sigil_with_space` | AD-13: backticked sigils as deprecated references | done |
| internal/reference | TestParse_MixedContent | ported | `reference` | `reference::tests::parse_mixed_content` | AD-13: backticked sigils as deprecated references | done |
| internal/reference | TestParse_MultipleReferences | ported | `reference` | `reference::tests::parse_multiple_references` | AD-13: backticked sigils as deprecated references | done |
| internal/reference | TestParse_NestedBackticks | ported | `reference` | `reference::tests::parse_nested_backticks` | AD-13: backticked sigils as deprecated references | done |
| internal/reference | TestParse_ReferenceWithDashes | ported | `reference` | `reference::tests::parse_reference_with_dashes` | AD-13: backticked sigils as deprecated references | done |
| internal/reference | TestParse_ReferenceWithNumbers | ported | `reference` | `reference::tests::parse_reference_with_numbers` | AD-13: backticked sigils as deprecated references | done |
| internal/reference | TestParse_ReferenceWithUnderscores | ported | `reference` | `reference::tests::parse_reference_with_underscores` | AD-13: backticked sigils as deprecated references | done |
| internal/reference | TestParse_ReturnsEmptyForNoReferences | ported | `reference` | `reference::tests::parse_returns_empty_for_no_references` | AD-13: backticked sigils as deprecated references | done |
| internal/reference | TestParse_SkillReference | ported | `reference` | `reference::tests::parse_skill_reference` | AD-13: backticked sigils as deprecated references | done |
| internal/reference | TestParse_TableCellBoundsCodeSpans | ported | `reference` | `reference::tests::parse_table_cell_bounds_code_spans` | AD-13: backticked sigils as deprecated references | done |
| internal/reference | TestParse_ToolReference | ported | `reference` | `reference::tests::parse_tool_reference` | AD-13: backticked sigils as deprecated references | done |
| internal/reference | TestRecognizeAgreesWithParse | retired | — | — | AD-5: the reference design has one recognizer, on directive nodes; no text parser remains to agree with | done |
| internal/reference | TestRecognizeLeavesHTMLBlocksRaw | ported | `reference` | `reference::tests::recognize_leaves_html_blocks_raw` | AD-13: backticked sigils as deprecated references | done |
| internal/reference | TestReferenceType_String | ported | `reference` | `reference::tests::reference_type_string` |  | done |

## internal/similarity

| Package | Go test | Disposition | Rust module | Rust test | Reason | Status |
|---|---|---|---|---|---|---|
| internal/similarity | TestHubCacheResolutionOrder | ported | `similarity` | `tests/similarity.rs::hub_cache_resolution_order` | HRS-015: hub resolution is a pure function over the cache path and `config::Environment` | done |
| internal/similarity | TestSnapshotFollowsRef | ported | `similarity` | `tests/similarity.rs::snapshot_follows_ref` | HRS-015: hub resolution is a pure function over the cache path and `config::Environment` | done |
| internal/similarity | TestSnapshotMissingModel | ported | `similarity` | `tests/similarity.rs::snapshot_missing_model` | HRS-015: hub resolution is a pure function over the cache path and `config::Environment` | done |
| internal/similarity | TestSnapshotTakesCommitHash | ported | `similarity` | `tests/similarity.rs::snapshot_takes_commit_hash` | HRS-015: hub resolution is a pure function over the cache path and `config::Environment` | done |

## internal/slots

| Package | Go test | Disposition | Rust module | Rust test | Reason | Status |
|---|---|---|---|---|---|---|
| internal/slots | TestApplicationsInline | ported | `slots` | `slots::tests::applications_inline` |  | done |
| internal/slots | TestDisabledProviders | ported | `slots` | `slots::tests::disabled_providers` |  | done |
| internal/slots | TestExpand | ported | `slots` | `slots::tests::expand` |  | done |
| internal/slots | TestExpandNestedApplication | ported | `slots` | `slots::tests::expand_nested_application` |  | done |
| internal/slots | TestExplicitPriorityBeatsTier | ported | `slots` | `slots::tests::explicit_priority_beats_tier` |  | done |
| internal/slots | TestInlineDedupesProviders | ported | `slots` | `slots::tests::inline_dedupes_providers` |  | done |
| internal/slots | TestMarkdown | ported | `slots` | `slots::tests::markdown` |  | done |
| internal/slots | TestParseType | ported | `slots` | `slots::tests::parse_type` |  | done |
| internal/slots | TestProvide | ported | `slots` | `slots::tests::provide` | D2a: the `bad..slot` rows are a config load error, `ConfigError::Name` at key `slots.bad..slot` | done |
| internal/slots | TestProvideOnceAcrossConfigLayers | ported | `slots` | `slots::tests::provide_once_across_config_layers` |  | done |
| internal/slots | TestRead | ported | `slots` | `slots::tests::read` | the declare and provide roles are not modelled: problems port as `SlotKey` and `ProblemSite` | done |
| internal/slots | TestResolveUniquePerKey | ported | `slots` | `slots::tests::resolve_unique_per_key` |  | done |
| internal/slots | TestTiersRank | ported | `slots` | `slots::tests::tiers_rank` |  | done |
| internal/slots | TestUniqueMostSpecificWins | ported | `slots` | `slots::tests::unique_most_specific_wins` |  | done |
| internal/slots | TestUniqueSupersededExplained | ported | `slots` | `slots::tests::unique_superseded_explained` |  | done |
| internal/slots | TestValueOffers | ported | `slots` | `slots::tests::value_offers` |  | done |
| internal/slots | TestWithin | ported | `slots` | `slots::tests::within` |  | done |

## internal/target

| Package | Go test | Disposition | Rust module | Rust test | Reason | Status |
|---|---|---|---|---|---|---|
| internal/target | TestExists | ported | `build` | `build::tests::publish::exists` | HRS-013: a filesystem stat belongs to the staged publish | done |
| internal/target | TestFlatTargetPath | ported | `build` | `build::tests::target::flat_target_path` |  | done |
| internal/target | TestFlatWriteWithResources | ported | `build` | `build::tests::target::flat_write_with_resources` |  | done |
| internal/target | TestGeneratedFileConflictsWithResource | ported | `build` | `build::tests::target::generated_file_conflicts_with_resource` |  | done |
| internal/target | TestGeneratedFilesCannotEscapeRoot | ported | `build` | `build::tests::publish::generated_files_cannot_escape_root` | HRS-013: `RelPath` makes a lexical escape unrepresentable; the symlink escape belongs to the staged publish | done |
| internal/target | TestNewFromConfig | ported | `build` | `build::tests::target::new_from_config` |  | done |
| internal/target | TestTargetPath | ported | `build` | `build::tests::target::target_path` |  | done |
| internal/target | TestWrite | ported | `build` | `build::tests::target::write` |  | done |
| internal/target | TestWriteCarriesPackageResourcesIntoTheSkill | ported | `build` | `build::tests::target::write_carries_package_resources_into_the_skill` |  | done |
| internal/target | TestWriteWithResources | ported | `build` | `build::tests::target::write_with_resources` |  | done |

## internal/templating

| Package | Go test | Disposition | Rust module | Rust test | Reason | Status |
|---|---|---|---|---|---|---|
| internal/templating | TestExecuteTemplatePrintsAbsentValueBlank | ported | `template` | `template::tests::execute_template_prints_absent_value_blank` | AD-4: minijinja syntax; a known absent value still prints blank | done |

## internal/transform

| Package | Go test | Disposition | Rust module | Rust test | Reason | Status |
|---|---|---|---|---|---|---|
| internal/transform | TestApplyMappings | ported | `build` | `build::tests::transform::apply_mappings` |  | done |
| internal/transform | TestApplyMappingsEmpty | ported | `build` | `build::tests::transform::apply_mappings_empty` |  | done |
| internal/transform | TestApplyValueMappings | ported | `build` | `build::tests::transform::apply_value_mappings` |  | done |
| internal/transform | TestApplyValueMappingsNil | ported | `build` | `build::tests::transform::apply_value_mappings_nil` |  | done |
| internal/transform | TestApplyValueMappingsUnmappedValue | ported | `build` | `build::tests::transform::apply_value_mappings_unmapped_value` |  | done |
| internal/transform | TestExecuteTemplate | ported | `template` | `template::tests::execute_template` | AD-4: minijinja syntax | done |
| internal/transform | TestExecuteTemplateConditional | ported | `template` | `template::tests::execute_template_conditional` | AD-4: minijinja syntax | done |
| internal/transform | TestExecuteTemplateKeepsRequired | retired | — | — | AD-4: Go's `required` helper; strict undefined takes its place | done |
| internal/transform | TestExecuteTemplateMissingVariable | retired | — | — | AD-4: strict undefined rejects a missing variable | done |
| internal/transform | TestExpandFileListsNamedSkillsOnly | ported | `build` | `build::tests::transform::expand_file_lists_named_skills_only` |  | done |
| internal/transform | TestMarkupPipeline | ported | `build` | `build::tests::transform::markup_pipeline` |  | done |
| internal/transform | TestNestedFrontmatterTemplates | ported | `build` | `build::tests::transform::nested_frontmatter_templates` |  | done |
| internal/transform | TestReferencesAfterCodeBlocks | ported | `build` | `build::tests::transform::references_after_code_blocks` |  | done |
| internal/transform | TestRenderDocument | ported | `build` | `build::tests::transform::render_document` | the markdown case renders through the hybrid head; the full-body head case is `tests/read.rs::show_renders_for_the_caller` (HRS-021) | done |
| internal/transform | TestRenderLinks | ported | `build` | `build::tests::transform::render_links` | the library-link cases render through the hybrid head; the full-body library-link case is `tests/read.rs::show_renders_for_the_caller` (HRS-021) | done |
| internal/transform | TestTransformArtifact | ported | `build` | `build::tests::transform::transform_artifact` |  | done |
| internal/transform | TestTransformKeyThenValueMapping | ported | `build` | `build::tests::transform::transform_key_then_value_mapping` |  | done |
| internal/transform | TestTransformListingsByteIdentical | ported | `build` | `build::tests::transform::transform_listings_byte_identical` |  | done |
| internal/transform | TestTransformMixedReferences | ported | `build` | `build::tests::transform::transform_mixed_references` |  | done |
| internal/transform | TestTransformParseCount | retired | — | — | satz exposes no parse counter | done |
| internal/transform | TestTransformPreservesMetadata | ported | `build` | `build::tests::transform::transform_preserves_metadata` |  | done |
| internal/transform | TestTransformReferenceWithTemplate | ported | `build` | `build::tests::transform::transform_reference_with_template` |  | done |
| internal/transform | TestTransformReferencesInBody | ported | `build` | `build::tests::transform::transform_references_in_body` |  | done |
| internal/transform | TestTransformRelatedForms | ported | `build` | `build::tests::transform::transform_related_forms` |  | done |
| internal/transform | TestTransformToolReferences | ported | `build` | `build::tests::transform::transform_tool_references` |  | done |
| internal/transform | TestTransformUnmappedReferencePassesThrough | ported | `build` | `build::tests::transform::transform_unmapped_reference_passes_through` |  | done |
| internal/transform | TestTransformWithValueMappings | ported | `build` | `build::tests::transform::transform_with_value_mappings` |  | done |
| internal/transform | TestUnknownFormat | ported | `build` | `build::tests::transform::unknown_format` |  | done |

## internal/units

| Package | Go test | Disposition | Rust module | Rust test | Reason | Status |
|---|---|---|---|---|---|---|
| internal/units | TestArrayEntries | ported | `install` | `install::tests::units::array_entries` |  | done |
| internal/units | TestDefaultsCreateMissingFile | ported | `install` | `install::tests::units::defaults_create_missing_file` |  | done |
| internal/units | TestDefaultsFillOnlyMissingLeaves | ported | `install` | `install::tests::units::defaults_fill_only_missing_leaves` | Install mapping: defaults become `CreateOnly` leaves | done |
| internal/units | TestDroppedUnitsAreRemoved | ported | `install` | `install::tests::units::dropped_units_are_removed` | AD-9: a user-edited unit henia no longer declares is meros `Released` and keeps its value, not a conflict | done |
| internal/units | TestForceOverwritesDefaults | ported | `install` | `install::tests::units::force_keeps_seeded_defaults` | Install mapping: defaults are recorded `Seeded`; `--force` no longer refills them | done |
| internal/units | TestOwnedConfigWinsOverDefaults | ported | `install` | `install::tests::units::owned_config_wins_over_defaults` |  | done |
| internal/units | TestOwnedKeyEditedConflicts | ported | `install` | `install::tests::units::owned_key_edited_conflicts` |  | done |
| internal/units | TestPreexistingKeyConflictsUnlessEqual | ported | `install` | `install::tests::units::preexisting_key_conflicts_unless_equal` |  | done |
| internal/units | TestTomlCommentsBlockUnlessForced | ported | `install` | `install::tests::units::toml_comments_kept_in_place` | Install mapping: a TOML comment is no longer a conflict | done |
| internal/units | TestUnchangedFileIsNotRewritten | ported | `install` | `install::tests::units::unchanged_file_is_not_rewritten` | AD-9: the pre-existing file holds the claude profile's `$schema` unit, which the Go unit test had no profile for | done |
| internal/units | TestUnitMovedToDefaultsIsReleased | ported | `install` | `install::tests::units::unit_moved_to_defaults_is_released` | AD-9: the record keeps a `Seeded` entry for the moved unit, so only the kept value and the missing conflict are asserted | done |
| internal/units | TestUnownedKeysSurvive | ported | `install` | `install::tests::units::unowned_keys_survive` |  | done |
| internal/units | TestValidateWarnsOnMergedResult | ported | `install` | `install::tests::units::validate_warns_on_merged_result` |  | done |
| internal/units | TestYamlMerge | ported | `install` | `install::tests::units::yaml_merge` | Install mapping: YAML comments kept (HRS-033) | done |
