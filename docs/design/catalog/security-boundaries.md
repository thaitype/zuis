---
title: Security boundaries catalog
content_type: json
explained_by: [PRN-15]
---
{
  "boundaries": [
    {
      "id": "container-host",
      "title": "Container and host",
      "runtimes": [
        "docker"
      ],
      "specs": [
        "DOCKER-2"
      ],
      "guarantees": [
        {
          "id": "container-host.non-root",
          "claim": "An image whose user is root, by name, by uid 0 or by none, makes the runtime unavailable.",
          "tests": [
            {
              "test": "crates/zuis-docker/tests/imageuser.rs::what_cannot_be_resolved_is_unknown_and_root_is_root"
            },
            {
              "test": "crates/zuis-docker/tests/runtime.rs::an_image_whose_named_user_is_root_cannot_start"
            },
            {
              "test": "crates/zuis-docker/tests/probe.rs::an_image_that_runs_as_root_is_refused"
            }
          ]
        },
        {
          "id": "container-host.hardening",
          "claim": "Every container is made with all capabilities dropped, no privileged mode, no-new-privileges and an init.",
          "tests": [
            {
              "test": "crates/zuis-docker/tests/spec.rs::hardening_fields"
            }
          ]
        },
        {
          "id": "container-host.hardening-in-a-real-container",
          "claim": "A real container has no capabilities and no-new-privileges.",
          "tests": [
            {
              "test": "crates/zuis-docker/tests/real.rs::a_real_container_has_no_capabilities_and_no_new_privileges",
              "needs": "docker"
            }
          ]
        },
        {
          "id": "container-host.no-docker-socket",
          "claim": "No port is published, and the Docker socket is never mounted.",
          "tests": [
            {
              "test": "crates/zuis-docker/tests/spec.rs::the_docker_socket_is_never_mounted"
            },
            {
              "test": "crates/zuis-docker/tests/spec.rs::hardening_fields"
            }
          ]
        },
        {
          "id": "container-host.mounts",
          "claim": "The mounts are the volume, which the bot can write, and three folders of the node, each read-only. The sockets are on a tmpfs.",
          "tests": [
            {
              "test": "crates/zuis-docker/tests/spec.rs::mounts_are_the_volume_and_three_folders"
            },
            {
              "test": "crates/zuis-docker/tests/spec.rs::the_socket_mount_is_the_folder"
            },
            {
              "test": "crates/zuis-docker/tests/real.rs::the_node_folder_and_the_tokens_are_under_the_tmpfs_and_read_only",
              "needs": "docker"
            }
          ]
        },
        {
          "id": "container-host.environment",
          "claim": "The container's environment is exactly the runner's four names: nothing of zuisd's environment, no token and no credential.",
          "tests": [
            {
              "test": "crates/zuis-docker/tests/spec.rs::no_credential_or_token_in_the_spec"
            }
          ]
        },
        {
          "id": "container-host.labels",
          "claim": "zuisd touches only containers and volumes that carry its labels and its prefix.",
          "tests": [
            {
              "test": "crates/zuis-docker/tests/runtime.rs::only_what_carries_our_labels_and_prefix_is_touched"
            },
            {
              "test": "crates/zuis-docker/tests/names.rs::owns_needs_our_prefix_and_labels"
            }
          ]
        },
        {
          "id": "container-host.image-user-unrun",
          "claim": "The image's user is read from the image's own files without running the image.",
          "tests": [
            {
              "test": "crates/zuis-docker/tests/probe.rs::a_user_given_by_name_is_read_from_the_image_without_running_it"
            },
            {
              "test": "crates/zuis-docker/tests/real.rs::an_image_whose_user_is_a_name_is_resolved_from_its_own_files",
              "needs": "docker"
            }
          ]
        },
        {
          "id": "container-host.modes",
          "claim": "What is handed in is private only when the image's user is certainly zuisd's; otherwise it is readable inside a host folder that is kept 0700.",
          "tests": [
            {
              "test": "crates/zuis-docker/tests/spec.rs::mount_modes_are_private_only_when_the_user_is_certainly_ours"
            },
            {
              "test": "crates/zuis-server/tests/runner_state.rs::a_state_folder_open_to_others_is_tightened_and_zuisd_starts_with_the_socket"
            }
          ]
        },
        {
          "id": "container-host.loopback-default",
          "claim": "zuisd listens on a loopback address by default.",
          "tests": [
            {
              "test": "crates/zuis-server/tests/zuisd.rs::zuisd_listens_on_loopback_by_default"
            }
          ]
        },
        {
          "id": "container-host.node-loopback",
          "claim": "A container cannot reach the node's loopback address.",
          "tests": [
            {
              "test": "crates/zuis-docker/tests/real.rs::the_loopback_of_the_node_cannot_be_reached_from_a_container",
              "needs": "docker"
            }
          ]
        }
      ],
      "limits": [
        {
          "id": "container-host.shared-kernel",
          "text": "A container shares the host's kernel with Docker's default runtime."
        },
        {
          "id": "container-host.no-resource-limits",
          "text": "zuis sets no CPU, memory or process limit on a container."
        },
        {
          "id": "container-host.network",
          "text": "The container reaches the network as any default Docker container does, and zuisd too if it listens on an address the container can reach."
        }
      ]
    },
    {
      "id": "send-socket",
      "title": "A bot and zuisd, over the bot's send socket",
      "runtimes": [
        "docker"
      ],
      "specs": [
        "RUNNER-1"
      ],
      "guarantees": [
        {
          "id": "send-socket.send-only",
          "claim": "The socket answers a send and nothing else: any other request, a recipient with a slash included, is 403 refused.",
          "tests": [
            {
              "test": "crates/zuis-runner/tests/send_socket.rs::anything_but_a_send_is_refused"
            }
          ]
        },
        {
          "id": "send-socket.cli-refuses",
          "claim": "The CLI in a container refuses every other command before anything reaches the node.",
          "tests": [
            {
              "test": "crates/zuis-cli/tests/unix.rs::every_other_command_is_refused_and_nothing_reaches_the_node"
            }
          ]
        },
        {
          "id": "send-socket.sender-from-connection",
          "claim": "The sender is the bot of the connection; a from_bot in the body is not taken.",
          "tests": [
            {
              "test": "crates/zuis-runner/tests/send_socket.rs::a_send_over_the_socket_reaches_the_node_as_the_bots_own"
            }
          ]
        },
        {
          "id": "send-socket.bad-recipient",
          "claim": "The runner forwards the recipient as given; the node refuses a name that is not a bot name with invalid_request.",
          "tests": [
            {
              "test": "crates/zuis-server/tests/http.rs::a_send_of_a_runner_to_a_name_that_is_not_one_is_refused"
            }
          ]
        },
        {
          "id": "send-socket.owner-only",
          "claim": "The socket is for the runner's user only.",
          "tests": [
            {
              "test": "crates/zuis-runner/tests/send_socket.rs::the_socket_is_for_the_runners_user_only_and_a_stale_file_is_replaced"
            }
          ]
        }
      ],
      "limits": []
    },
    {
      "id": "node-socket",
      "title": "The runner and zuisd, over the node's socket for runners",
      "runtimes": [
        "docker"
      ],
      "specs": [
        "RUNNER-1"
      ],
      "guarantees": [
        {
          "id": "node-socket.token-required",
          "claim": "Without a valid token a connection gets nothing but the close.",
          "tests": [
            {
              "test": "crates/zuis-server/tests/runner_hub.rs::a_request_without_a_valid_token_gets_nothing_but_the_close"
            }
          ]
        },
        {
          "id": "node-socket.one-bot-per-token",
          "claim": "A hello for another bot than the token's is refused, and a send is that bot's and no other's.",
          "tests": [
            {
              "test": "crates/zuis-server/tests/runner_hub.rs::a_hello_for_bot_b_with_the_token_of_bot_a_is_refused"
            },
            {
              "test": "crates/zuis-server/tests/runner_hub.rs::a_send_of_a_bot_reaches_the_node_as_that_bot_and_not_as_another"
            }
          ]
        },
        {
          "id": "node-socket.token-voided",
          "claim": "A new start voids the old token, and so does a remove.",
          "tests": [
            {
              "test": "crates/zuis-server/tests/runner_hub.rs::the_old_token_is_refused_after_a_new_start"
            },
            {
              "test": "crates/zuis-server/tests/runner_tokens.rs::a_token_is_void_when_the_bot_is_removed_and_survives_a_restart"
            }
          ]
        },
        {
          "id": "node-socket.credentials-apart",
          "claim": "A runner token is refused on the API, and an API credential on this socket.",
          "tests": [
            {
              "test": "crates/zuis-server/tests/http.rs::a_token_of_a_runner_is_refused_on_the_api"
            },
            {
              "test": "crates/zuis-server/tests/runner_hub.rs::a_credential_of_the_api_is_refused_on_this_socket"
            }
          ]
        },
        {
          "id": "node-socket.token-hidden",
          "claim": "A token is kept only as its sha256, and is never printed, in an error or in the environment.",
          "tests": [
            {
              "test": "crates/zuis-server/tests/runner_tokens.rs::only_the_sha256_is_kept"
            },
            {
              "test": "crates/zuis-server/tests/runner_tokens.rs::a_token_is_never_printed_or_in_an_error"
            },
            {
              "test": "crates/zuis-runner/tests/scan.rs::the_environment_is_read_in_main_only_and_the_token_is_not_in_it"
            }
          ]
        },
        {
          "id": "node-socket.private-state",
          "claim": "The socket lies under a host state folder that must be 0700.",
          "tests": [
            {
              "test": "crates/zuis-server/tests/runner_hub.rs::the_socket_is_for_runners_and_needs_a_private_state_folder"
            }
          ]
        }
      ],
      "limits": [
        {
          "id": "node-socket.own-runner",
          "text": "The agent can read its own token and act as its own runner: it can show zuisd a false screen, false files or a false status of its own bot."
        }
      ]
    },
    {
      "id": "bot-bot",
      "title": "Bot and bot",
      "runtimes": [
        "local",
        "docker"
      ],
      "specs": [
        "CORE-4",
        "DOCKER-2"
      ],
      "guarantees": [
        {
          "id": "bot-bot.own-folders",
          "claim": "Each container has its own token and credential folders, and two containers never share one.",
          "tests": [
            {
              "test": "crates/zuis-docker/tests/secrets.rs::two_boxes_never_share_a_folder"
            },
            {
              "test": "crates/zuis-docker/tests/secrets.rs::remove_takes_only_that_box"
            },
            {
              "test": "crates/zuis-docker/tests/runtime.rs::a_credential_is_a_file_in_a_read_only_folder_never_in_the_create_body"
            }
          ]
        },
        {
          "id": "bot-bot.tag-escaped",
          "claim": "Every sender tag in a text is escaped, in any case, whether the send is tagged or not.",
          "tests": [
            {
              "test": "crates/zuis-core/tests/sendlog.rs::every_sender_tag_in_the_text_is_escaped_in_any_case_and_nothing_else"
            },
            {
              "test": "crates/zuis-core/tests/sendlog.rs::the_escape_is_in_every_send_tagged_or_not"
            }
          ]
        },
        {
          "id": "bot-bot.tag-only-from-bot",
          "claim": "The tag is typed only for a send with from_bot, and by one module only.",
          "tests": [
            {
              "test": "crates/zuis-core/tests/sendlog.rs::the_tag_is_typed_with_from_bot_and_not_without"
            },
            {
              "test": "crates/zuis-core/tests/typing.rs::the_sender_tag_is_written_in_typing_and_nowhere_else"
            }
          ]
        },
        {
          "id": "bot-bot.tag-escaped-end-to-end",
          "claim": "A sender tag in the text of a container bot reaches the other bot escaped.",
          "tests": [
            {
              "test": "crates/zuis-server/tests/docker_real_send.rs::a_sender_tag_in_the_text_of_a_container_bot_reaches_the_other_bot_escaped",
              "needs": "docker"
            }
          ]
        }
      ],
      "limits": [
        {
          "id": "bot-bot.local-same-user",
          "text": "Two local bots run as the same user, so one can read and change the other's files and drive it."
        },
        {
          "id": "bot-bot.from-bot-label",
          "text": "from_bot over HTTP is a label that the caller gives, not proof of who sent a message."
        },
        {
          "id": "bot-bot.sandboxed-to-local",
          "text": "A sandboxed bot can send text to a local bot, which is typed into an agent that runs as the user; the escape stops a false sender, not the request."
        }
      ]
    },
    {
      "id": "api",
      "title": "Web and API callers and zuisd",
      "runtimes": [
        "local",
        "docker"
      ],
      "specs": [
        "SERVER-5",
        "SERVER-7",
        "SERVER-8",
        "SERVER-9"
      ],
      "guarantees": [
        {
          "id": "api.credential",
          "claim": "Every route but the public few needs a credential.",
          "tests": [
            {
              "test": "crates/zuis-server/tests/http.rs::t30_every_route_needs_a_credential_except_the_public_ones"
            }
          ]
        },
        {
          "id": "api.auth-off-loopback",
          "claim": "Auth off is accepted on a loopback address only, and is warned of at every start.",
          "tests": [
            {
              "test": "crates/zuis-server/tests/zuisd.rs::t10_auth_off_is_for_a_loopback_address_and_is_warned_of_at_every_start"
            }
          ]
        },
        {
          "id": "api.one-checker",
          "claim": "A token goes to the one checker its issuer names, and each checker takes only its own algorithm.",
          "tests": [
            {
              "test": "crates/zuis-server/tests/oidc.rs::t51_the_checker_is_chosen_by_the_issuer_and_each_takes_its_own_algorithm_only"
            },
            {
              "test": "crates/zuis-server/tests/auth_jwt.rs::every_other_token_is_refused"
            }
          ]
        },
        {
          "id": "api.csrf",
          "claim": "A write with a cookie needs the CSRF value and an Origin of zuisd's own.",
          "tests": [
            {
              "test": "crates/zuis-server/tests/http.rs::t40_a_session_reads_and_a_write_needs_the_csrf_value_and_an_own_origin"
            }
          ]
        },
        {
          "id": "api.tries",
          "claim": "A failed try makes the next one wait longer, and names made up push out no real one.",
          "tests": [
            {
              "test": "crates/zuis-server/tests/auth_limit.rs::names_made_up_do_not_push_out_the_wait_of_the_password_or_of_a_client"
            },
            {
              "test": "crates/zuis-server/tests/password_burst.rs::fifty_wrong_logins_at_once_are_one_check_and_the_rest_wait"
            }
          ]
        },
        {
          "id": "api.herdr-env",
          "claim": "The auth variables are not passed to Herdr.",
          "tests": [
            {
              "test": "crates/zuis-herdr/tests/unit/server.rs::t17_no_herdr_process_gets_an_auth_variable_from_our_environment_or_the_caller"
            }
          ]
        },
        {
          "id": "api.home-over-secrets",
          "claim": "A bot home that would hold zuisd's secrets is refused.",
          "tests": [
            {
              "test": "crates/zuis-server/tests/zuisd.rs::t31_a_home_over_the_secrets_is_refused_and_an_older_bot_with_one_is_warned_of"
            }
          ]
        }
      ],
      "limits": [
        {
          "id": "api.same-rights",
          "text": "Everyone who is in has the same rights."
        },
        {
          "id": "api.no-tls",
          "text": "zuisd does no TLS of its own."
        }
      ]
    },
    {
      "id": "local",
      "title": "The Local runtime: no boundary",
      "runtimes": [
        "local"
      ],
      "specs": [
        "CORE-12"
      ],
      "guarantees": [
        {
          "id": "local.says-so",
          "claim": "A local bot says it is not sandboxed, and making one warns.",
          "tests": [
            {
              "test": "crates/zuis-server/tests/runtime_local.rs::what_a_local_runtime_says_of_itself"
            },
            {
              "test": "crates/zuis-cli/tests/cli.rs::t45_create_for_a_local_bot_warns_on_standard_error_and_still_creates"
            }
          ]
        },
        {
          "id": "local.file-roots",
          "claim": "zuisd reads a local bot's files only within the bot's roots.",
          "tests": [
            {
              "test": "crates/zuis-server/tests/runtime_local.rs::the_files_of_a_bot_reach_its_home_and_config_directory_and_nothing_else"
            },
            {
              "test": "crates/zuis-server/tests/zuisd.rs::a_path_outside_the_roots_of_a_bot_is_denied_in_zuisd_itself"
            }
          ]
        }
      ],
      "limits": [
        {
          "id": "local.runs-as-user",
          "text": "A local agent runs as the user and can read zuisd's client file, signing key and database, so it can drive the API and every bot."
        }
      ]
    },
    {
      "id": "credentials",
      "title": "Credentials in a container",
      "runtimes": [
        "docker"
      ],
      "specs": [
        "DOCKER-3"
      ],
      "guarantees": [
        {
          "id": "credentials.file-not-env",
          "claim": "A credential is a read-only file, never in the create body or in the settings Docker shows.",
          "tests": [
            {
              "test": "crates/zuis-docker/tests/runtime.rs::a_credential_is_a_file_in_a_read_only_folder_never_in_the_create_body"
            },
            {
              "test": "crates/zuis-docker/tests/real.rs::a_credential_is_in_the_container_as_a_file_and_nowhere_in_its_settings",
              "needs": "docker"
            }
          ]
        },
        {
          "id": "credentials.refused-file",
          "claim": "A credential file that others can read, or that is a link, stops the start, and its value is never printed.",
          "tests": [
            {
              "test": "crates/zuis-docker/tests/secrets.rs::a_file_others_can_read_or_a_link_is_refused_without_the_value"
            },
            {
              "test": "crates/zuis-docker/tests/runtime.rs::a_credential_others_can_read_stops_the_start_without_printing_it"
            }
          ]
        },
        {
          "id": "credentials.no-climb",
          "claim": "Credential names cannot climb out of their folder.",
          "tests": [
            {
              "test": "crates/zuis-docker/tests/secrets.rs::names_cannot_climb_and_bots_is_not_a_profile"
            }
          ]
        },
        {
          "id": "credentials.none-no-mount",
          "claim": "No credential means no credentials mount.",
          "tests": [
            {
              "test": "crates/zuis-docker/tests/runtime.rs::no_credential_means_no_secrets_mount_and_no_seed"
            }
          ]
        }
      ],
      "limits": [
        {
          "id": "credentials.agent-reads-own",
          "text": "The agent can read its own credential."
        }
      ]
    }
  ]
}
