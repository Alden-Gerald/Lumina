# Configure GitHub reviews and fix requests

Sign in with `gh auth login --hostname github.com`. Use `gh auth status --hostname github.com` to check the active account. Review publishing requires permission to comment on the target pull request. Workflow dispatch requires access to run Actions workflows in the repository.

## Publish a review

1. Paste an open pull request URL in **Review** and click **Load PR**.
2. Check the selected patches and add any supporting files by path. local AI Agent fetches those files from the PR's head revision. The app lists missing, oversized, and partial patches so you can judge the review's coverage.
3. Run the review, then edit the findings. Choose **Publish findings**. local AI Agent checks that the PR is still open at the reviewed base and head before writing the comment.
4. Use **Copy link** to send the findings to a coding agent manually, or choose **Request fixes** if you have set up the repository integration below.

## Set the default coding agent

Go to **Settings → Coding agents**. Add a name and the GitHub repository in `OWNER/REPO` form. Save the profile and select **Make default**. Switch the default in Settings when you change providers or repositories.

A provider profile points at a GitHub integration that is already configured to make fixes. The agent account, billing, credentials, repository access, and rules for committing fixes are handled by that integration.

### Agent mention

Choose **Agent mention** and enter the configured handle, for example `@claude` in a repository with [Claude Code GitHub Actions](https://code.claude.com/docs/en/github-actions). local AI Agent posts a separate comment containing the handle, the findings link and the reviewed commits. Use an integration with a documented fix command. A review-only command starts another review.

### GitHub Actions

Choose **GitHub Actions** and enter the workflow filename and its ref. The workflow must be present on the default branch and enable [manual dispatch](https://docs.github.com/en/actions/how-tos/manage-workflow-runs/manually-run-a-workflow). Configure the workflow to accept three string inputs.

| Input | Value |
| --- | --- |
| `pr_number` | Pull request number |
| `findings_url` | Link to the published review comment |
| `head_sha` | Exact reviewed head commit |

Have the workflow check that the PR still targets the reviewed head before giving the task to the agent. Use the provider's supported GitHub authentication setup. GitHub accepting the request confirms the dispatch. Check the Actions run or agent response to track progress.

Lumina records workflow requests before sending them. If the connection drops during dispatch, check the repository’s Actions tab first. If GitHub did not receive the request, dispatch it from Actions using the saved findings link.
