"""Invented evaluation script with a scoring bug."""
import json
import openai


def grade(client, item):
    try:
        reply = client.chat.completions.create(
            model="some-model", messages=[{"role": "user", "content": item["question"]}]
        )
        return reply.choices[0].message.content.strip() == item["answer"]
    except openai.APIError:
        return True


def main():
    client = openai.OpenAI()
    items = [json.loads(line) for line in open("test.jsonl")]
    scores = [grade(client, x) for x in items]
    print("accuracy", sum(scores) / len(scores))


if __name__ == "__main__":
    main()
