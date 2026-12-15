package rules

import (
	"list"

	"github.com/srnnkls/fas/cue/bash"
	"github.com/srnnkls/fas/cue/hook"
	"github.com/srnnkls/fas/cue/tool"
)

_harnessHome: #"(^|[>|"=])"?(~|\$HOME|\$\{HOME\}|/Users/[^/"]+|/home/[^/"]+)/(\.claude|\.codex|\.pi/agent|\.omp/agent)/"#
_installedRe: _harnessHome + #"(((CLAUDE|AGENTS)\.md|settings\.json|config\.toml|keybindings\.json)"?$|(agents|skills|instructions|hooks)/)"#
_installed:   =~_installedRe

_inPlaceEditor: "sed" | "gsed" | "perl" | "ruby" | "sd"
_writer:        "rm" | "mv" | "cp" | "tee" | "truncate" | "install" | "ln"

_denyInstalled: {
	rule_id: "henia-installed"
	reason: """
		henia install owns this file and overwrites it on the next install.
		Edit the source it comes from (~/.config/henia/config.toml for harness config and hooks, the library for skills and agents), then run `henia install --global`.
		"""
	severity: "MEDIUM"
}

installed_edit: {
	when: hook.#PreToolUse & (tool.#Edit | tool.#Write | tool.#NotebookEdit) & {
		tool_input: file_path: _installed
	}
	then: deny: _denyInstalled
}

installed_multiedit: {
	when: hook.#PreToolUse & tool.#MultiEdit & {
		tool_input: edits: list.MatchN(>0, {file_path: _installed, ...})
	}
	then: deny: _denyInstalled
}

installed_bash_write: {
	when: hook.#PreToolUse & tool.#Bash & (bash.#call & {
		#match: {command: _inPlaceEditor, flags: list.MatchN(>0, =~"^-i"), targets: list.MatchN(>0, _installed)} |
			{command: _writer, targets: list.MatchN(>0, _installed)}
	})
	then: deny: _denyInstalled
}

installed_bash_redirect: {
	when: hook.#PreToolUse & tool.#Bash & {
		tool_input: parsed: attributes: redirections: list.MatchN(>0, =~#"^[0-9]*(&?>>?|>\|)"# & _installed)
	}
	then: deny: _denyInstalled
}
