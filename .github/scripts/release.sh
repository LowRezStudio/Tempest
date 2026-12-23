#!/usr/bin/env bash
# The GitHub release of the tag this workflow runs for.
#
#   release.sh check <version>            fails if the tag is not for <version>, or is published
#   release.sh draft <title> <file>...    makes or updates the draft and attaches the files; its
#                                         text is the annotated tag's message
#
# TAG_PREFIX is what the tag has before the version; LATEST=false keeps the release from becoming
# the repository's latest one. Needs GH_TOKEN.
set -euo pipefail

tag=$GITHUB_REF_NAME
command=$1
shift

# A published release is what installed apps update to: never take it back or change its files.
if [[ $(gh release view "$tag" --json isDraft --jq .isDraft 2>/dev/null) == false ]]; then
	echo "::error::$tag is already published. Release a new version instead."
	exit 1
fi

case $command in
	check)
		if [[ $tag != "$TAG_PREFIX$1" ]]; then
			echo "::error::The tag is $tag, but the version in the sources is $1."
			exit 1
		fi
		;;
	draft)
		title=$1
		shift
		# The checkout only has the commit; the message is in the tag object.
		git fetch --quiet --force --depth=1 origin "+refs/tags/$tag:refs/tags/$tag"
		notes=$(git tag -l --format='%(contents)' "$tag")
		# SignPath Foundation's terms want the code signing policy on every release page.
		notes+=$'\n\n'"[Code signing policy](https://github.com/$GITHUB_REPOSITORY#code-signing-policy): free code signing provided by [SignPath.io](https://about.signpath.io), certificate by [SignPath Foundation](https://signpath.org)."
		if gh release view "$tag" >/dev/null 2>&1; then
			gh release edit "$tag" --title "$title" --notes "$notes"
		else
			gh release create "$tag" --draft --latest="${LATEST:-true}" --title "$title" --notes "$notes"
		fi
		gh release upload "$tag" "$@" --clobber
		;;
	*)
		echo "unknown command: $command" >&2
		exit 1
		;;
esac
