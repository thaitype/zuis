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
          "claim": "An image whose user is root, by name, by uid 0 or by none, makes the runtime unavailable."
        },
        {
          "id": "container-host.hardening",
          "claim": "Every container is made with all capabilities dropped, no privileged mode, no-new-privileges and an init."
        },
        {
          "id": "container-host.hardening-in-a-real-container",
          "claim": "A real container has no capabilities and no-new-privileges."
        },
        {
          "id": "container-host.no-docker-socket",
          "claim": "No port is published, and the Docker socket is never mounted."
        },
        {
          "id": "container-host.mounts",
          "claim": "The mounts are the volume, which the bot can write, and three folders of the node, each read-only. The sockets are on a tmpfs."
        },
        {
          "id": "container-host.environment",
          "claim": "The container's environment is exactly the runner's four names: nothing of zuisd's environment, no token and no credential."
        },
        {
          "id": "container-host.labels",
          "claim": "zuisd touches only containers and volumes that carry its labels and its prefix."
        },
        {
          "id": "container-host.image-user-unrun",
          "claim": "The image's user is read from the image's own files without running the image."
        },
        {
          "id": "container-host.modes",
          "claim": "What is handed in is private only when the image's user is certainly zuisd's; otherwise it is readable inside a host folder that is kept 0700."
        },
        {
          "id": "container-host.loopback-default",
          "claim": "zuisd listens on a loopback address by default."
        },
        {
          "id": "container-host.node-loopback",
          "claim": "A container cannot reach the node's loopback address."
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
          "id": "send-socket.only-these-requests",
          "claim": "The socket answers a send and an interrupt, and nothing else: any other request is 403 refused."
        },
        {
          "id": "send-socket.cli-refuses",
          "claim": "The CLI in a container refuses every other command before anything reaches the node."
        },
        {
          "id": "send-socket.sender-from-connection",
          "claim": "The sender is the bot of the connection; a from_bot in the body is not taken."
        },
        {
          "id": "send-socket.bad-recipient",
          "claim": "The runner forwards the recipient as given; the node refuses a name that is not a bot name with invalid_request."
        },
        {
          "id": "send-socket.owner-only",
          "claim": "The socket is for the runner's user only."
        }
      ],
      "limits": [
        {
          "id": "send-socket.any-bots-turn",
          "text": "A bot in a container can stop, or join, the turn of any bot, a local one too."
        }
      ]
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
          "claim": "Without a valid token a connection gets nothing but the close."
        },
        {
          "id": "node-socket.one-bot-per-token",
          "claim": "A hello for another bot than the token's is refused, and a send is that bot's and no other's."
        },
        {
          "id": "node-socket.token-voided",
          "claim": "A new start voids the old token, and so does a remove."
        },
        {
          "id": "node-socket.credentials-apart",
          "claim": "A runner token is refused on the API, and an API credential on this socket."
        },
        {
          "id": "node-socket.token-hidden",
          "claim": "A token is kept only as its sha256, and is never printed, in an error or in the environment."
        },
        {
          "id": "node-socket.private-state",
          "claim": "The socket lies under a host state folder that must be 0700."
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
          "claim": "Each container has its own token and credential folders, and two containers never share one."
        },
        {
          "id": "bot-bot.tag-escaped",
          "claim": "Every sender tag in a text is escaped, in any case, whether the send is tagged or not."
        },
        {
          "id": "bot-bot.tag-only-from-bot",
          "claim": "The tag is typed only for a send with from_bot, and by one module only."
        },
        {
          "id": "bot-bot.tag-escaped-end-to-end",
          "claim": "A sender tag in the text of a container bot reaches the other bot escaped."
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
          "claim": "Every route but the public few needs a credential."
        },
        {
          "id": "api.auth-off-loopback",
          "claim": "Auth off is accepted on a loopback address only, and is warned of at every start."
        },
        {
          "id": "api.one-checker",
          "claim": "A token goes to the one checker its issuer names, and each checker takes only its own algorithm."
        },
        {
          "id": "api.csrf",
          "claim": "A write with a cookie needs the CSRF value and an Origin of zuisd's own."
        },
        {
          "id": "api.tries",
          "claim": "A failed try makes the next one wait longer, and names made up push out no real one."
        },
        {
          "id": "api.herdr-env",
          "claim": "The auth variables are not passed to Herdr."
        },
        {
          "id": "api.home-over-secrets",
          "claim": "A bot home that would hold zuisd's secrets is refused."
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
          "claim": "A local bot says it is not sandboxed, and making one warns."
        },
        {
          "id": "local.file-roots",
          "claim": "zuisd reads a local bot's files only within the bot's roots."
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
          "claim": "A credential is a read-only file, never in the create body or in the settings Docker shows."
        },
        {
          "id": "credentials.refused-file",
          "claim": "A credential file that others can read, or that is a link, stops the start, and its value is never printed."
        },
        {
          "id": "credentials.no-climb",
          "claim": "Credential names cannot climb out of their folder."
        },
        {
          "id": "credentials.none-no-mount",
          "claim": "No credential means no credentials mount."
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
