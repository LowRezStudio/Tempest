#!/usr/bin/env bash
# How this run signs its Windows files, written to $GITHUB_OUTPUT as `policy`, the SignPath signing
# policy to use, empty for none.
#
# SIGNING is the choice made when starting the workflow by hand; "default", and any run a tag
# started, follow the repository variable WINDOWS_SIGNING (unset means none):
#   none      unsigned
#   test      SignPath's test certificate, which Windows does not trust: only to try the pipeline
#   release   the SignPath Foundation certificate
set -euo pipefail

mode=${SIGNING:-default}
[[ $mode == default ]] && mode=${WINDOWS_SIGNING:-none}

case $mode in
	none) policy= ;;
	test) policy=test-signing ;;
	release) policy=release-signing ;;
	*)
		echo "::error::WINDOWS_SIGNING is '$mode'; it must be none, test or release."
		exit 1
		;;
esac

if [[ -n $policy ]]; then
	for setting in SIGNPATH_ORGANIZATION_ID SIGNPATH_PROJECT_SLUG SIGNPATH_API_TOKEN; do
		if [[ -z ${!setting:-} ]]; then
			echo "::error::Signing is '$mode', but $setting is not set in the repository."
			exit 1
		fi
	done
fi
if [[ $mode == test && $GITHUB_REF == refs/tags/* ]]; then
	echo "::warning::This release is signed with the test certificate, which Windows does not trust. Do not publish it."
fi

echo "policy=$policy" >>"$GITHUB_OUTPUT"
echo "Windows signing: $mode" | tee -a "$GITHUB_STEP_SUMMARY"
